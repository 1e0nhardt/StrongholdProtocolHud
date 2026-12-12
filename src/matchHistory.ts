/**
 * 对局历史（ADR-0065）的**纯内核**：把 Rust `history_list` / `history_get` 拿到的磁盘记录
 * 摊成界面直接能画的形状。
 *
 * 三条口径：
 *   ① **列表只认摘要**：`MatchSummary` 是 Rust 侧从 JSON 里逐格取的，缺字段就是 0 / 空串，
 *      这里只负责把它变成人话（日期分组 / `50 分钟` / `结算` / `15R · 4 人 · 漏 109`）；
 *   ② **详情不另立一套**：`matchSourceOf` 把一份落盘 JSON 还原成「记录板当时用的那份输入」——
 *      `records` + `session` + 种子，于是卡片可以直接复用 `hudRecords.ts::playerViewsOf`，
 *      历史与本局画的是同一段标记、同一套查表；
 *   ③ **缺数据就说缺**：昵称没读到写「玩家 N」，回合数读不到写「—」，解析失败的整份标出来，
 *      不许编一个看起来合理的数（HUD 全线口径）。
 *
 * 为什么不在前端读文件：窗口是 `focusable:false` 的 WebView，没有 fs 能力；路径校验、
 * 摘要缓存、删除都收在 Rust 侧（`src-tauri/src/history.rs`），这里只算展示。
 */
import type { LiveRoundEntry, LiveScene, LiveStatus, LiveSession, Records } from "./liveRounds";
import type { HudRun } from "./hudModel";

/** 一位玩家的列表摘要（Rust `MatchPlayerBrief`） */
export interface MatchPlayerBrief {
  index: number;
  /** 昵称（空串 = 没读到） */
  name: string;
  /** 策略 id（`band_*`；空串 = 没读到） */
  band: string;
  hp: number;
  /** 这个人整局漏了几只 */
  leaks: number;
  /** 是不是「自己」 */
  me: boolean;
}

/** 一份记录的摘要（列表的一行；Rust `MatchSummary`） */
export interface MatchSummary {
  /** 文件名，也是 `historyGet` / `historyDelete` 的唯一入参 */
  file: string;
  size: number;
  /** 文件最后修改时刻（Unix 毫秒） */
  mtime: number;
  savedAt: number;
  startedAt: number;
  endedAt: number;
  /** `settle` / `abandoned` / `unknown` */
  endReason: string;
  /** 本局获得的奖杯（`records.trophy`；老存档没有 → `null`） */
  trophy?: number | null;
  /** 本局怎么结束的（`records.settle`；老存档 / 中途退出没有 → `null`） */
  settle?: { kind: string; round: number } | null;
  stageSeed: number;
  phase: string;
  modeId: string;
  bossId: string;
  hiddenBossId: string;
  /** 战场两位编号（`"09"`；空串 = 没读到） */
  battlefieldNo: string;
  /** 本局抽中的 3 类特训（空数组 = 没读到） */
  enemyTypes: string[];
  selfIndex: number;
  selfHp: number;
  selfLeaks: number;
  /** 整局漏怪流水条数（与记录板同口径） */
  leaks: number;
  maxRound: number;
  players: MatchPlayerBrief[];
  /** 非空 = 这份 JSON 读不了 / 结构不对 */
  parseError: string | null;
}

/** `history_list` 的返回 */
export interface HistoryIndex {
  /** `matches\` 的绝对路径（悬停 / 定位用） */
  dir: string;
  matches: MatchSummary[];
}

/** 一份落盘 JSON（`history_get` 的返回；只写本功能用得到的格） */
export interface MatchFile {
  savedAt?: number;
  startedAt?: number;
  endedAt?: number;
  endReason?: string;
  stageSeed?: number;
  phase?: string;
  scene?: LiveScene | null;
  netScene?: {
    modeId?: string;
    stageId?: string;
    bossId?: string;
    hiddenBossId?: string;
    stageSeed?: number;
    selfIndex?: number;
    enemyTypes?: string[];
    bannedBonds?: string[];
    /** 每人一份「自选棋子 → 真实干员」（ADR-0115；老存档没有这一格） */
    players?: {
      index?: number;
      /** 玩家 uid（结算称号按它对回玩家；老存档没有这一格） */
      uid?: string;
      diy?: { chessId?: string; charId?: string }[];
    }[];
  } | null;
  status?: LiveStatus | null;
  hudRun?: HudRun | null;
  /**
   * **整局出怪排期**（ADR-0154）：`"1"`…`"15"` → 这一回合的原始出怪行（Rust `Snapshot.rounds`）。
   *
   * 2026-12-10 起才写进历史文件；**旧存档没有这一格** → `undefined`，界面写「旧存档没有出怪配置」，
   * 不拿空表冒充「这回合不出怪」。
   */
  rounds?: Record<string, LiveRoundEntry[]> | null;
  records: Records;
}

/** 一份记录还原出来的「记录板输入」（卡片只认这几样） */
export interface MatchSource {
  records: Records;
  /** 与实时那份 `LiveSession` 同形（`saved` 这里恒为 null：路径只有 Rust 有） */
  session: LiveSession;
  seed: number;
  selfIndex: number;
  /** 打过几回合（`status.round` → 各玩家回合号最大值 → 0） */
  maxRound: number;
  /** 整局漏怪流水条数 */
  leaks: number;
}

/** 日期分组（列表按天分块） */
export interface MatchDay {
  /** `2026-11-29`（排序 / key 用） */
  key: string;
  /** `今天` / `昨天` / `11-29` / `2025-12-31` */
  label: string;
  items: MatchSummary[];
}

const pad = (n: number) => String(n).padStart(2, "0");

/** Unix 秒 → 本地日期键 `2026-11-29`（0 / 非法值 → 空串） */
export function dayKeyOf(unixSec: number | null | undefined): string {
  if (!unixSec || !Number.isFinite(unixSec) || unixSec <= 0) return "";
  const d = new Date(unixSec * 1000);
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

/** 一行的时间戳：`11-29 21:04`（同一天也只写全 —— 详情头用它；列表行用 `clockOf`） */
export function stampOf(unixSec: number | null | undefined): string {
  if (!unixSec || !Number.isFinite(unixSec) || unixSec <= 0) return "";
  const d = new Date(unixSec * 1000);
  return `${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

/** 分组标题：今天 / 昨天 / `11-29` / `2025-12-31` */
export function dayLabelOf(unixSec: number, nowSec: number): string {
  const key = dayKeyOf(unixSec);
  if (!key) return "日期未读到";
  if (key === dayKeyOf(nowSec)) return "今天";
  if (key === dayKeyOf(nowSec - 86400)) return "昨天";
  const year = key.slice(0, 4);
  return year === dayKeyOf(nowSec).slice(0, 4) ? key.slice(5) : key;
}

/** 时长：`50 分钟` / `2 小时 05 分` / `<1 分钟`（没结束 → 空串） */
export function durationOf(m: MatchSummary): string {
  if (!m.startedAt || !m.endedAt || m.endedAt <= m.startedAt) return "";
  const min = Math.round((m.endedAt - m.startedAt) / 60);
  if (min < 1) return "<1 分钟";
  if (min < 60) return `${min} 分钟`;
  return `${Math.floor(min / 60)} 小时 ${pad(min % 60)} 分`;
}

/** 结束方式的人话：`结算` / `中途退出 · 第 8 回合` / `未标注` / `解析失败` */
export function resultOf(m: MatchSummary): string {
  if (m.parseError) return "解析失败";
  if (m.endReason === "settle") return "结算";
  if (m.endReason === "abandoned") {
    return m.maxRound > 0 ? `中途退出 · 第 ${m.maxRound} 回合` : "中途退出";
  }
  if (m.endedAt && m.startedAt) return "结束原因未标注";
  return "未标注";
}

/**
 * 结算结论的人话（ADR-0174 / 0180）：**`回合 N 通过` / `回合 N 失败`** —— 一局只报「打到第几回合、
 * 过没过」，不再把 R14 / R15 拆成两段写。
 *
 * `N` 取结算那一拍的回合号（`records.settle.round`）；老存档 / 读不到时按 `kind` 兜底
 * （`hideWin` / `hideFail` → 15，`normWin` / `normFail` → 14，`earlyFail` 用记录里的回合）。
 * `unknown` / 没读到 → 空串（不猜）。
 */
export function settleTextOf(s?: { kind: string; round: number } | null): string {
  if (!s) return "";
  const passed = s.kind === "hideWin" || s.kind === "normWin";
  const failed = s.kind === "hideFail" || s.kind === "normFail" || s.kind === "earlyFail";
  if (!passed && !failed) return "";
  const fallback: Record<string, number> = { hideWin: 15, hideFail: 15, normWin: 14, normFail: 14 };
  const n = s.round > 0 ? s.round : (fallback[s.kind] ?? 0);
  if (!n) return passed ? "通过" : "失败";
  return `回合 ${n} ${passed ? "通过" : "失败"}`;
}

/** 这条结论算不算「没走完」：列表 / 详情按它换颜色（`通过` 亮、`失败` 压暗红） */
export function settleFailed(s?: { kind: string } | null): boolean {
  return !!s && (s.kind === "hideFail" || s.kind === "normFail" || s.kind === "earlyFail");
}

/** 一行的数据密度：`15R · 4 人 · 漏 109`（0 的段不画） */
export function lineOf(m: MatchSummary): string {
  if (m.parseError) return "这份记录读不了";
  const parts: string[] = [];
  if (m.maxRound > 0) parts.push(`${m.maxRound}R`);
  if (m.players.length) parts.push(`${m.players.length} 人`);
  if (m.leaks > 0) parts.push(`漏 ${m.leaks}`);
  return parts.join(" · ");
}

/** 玩家的显示名：昵称没读到就写「玩家 N」（不猜） */
export function playerNameOf(p: MatchPlayerBrief): string {
  return p.name || `玩家 ${p.index}`;
}

/** 一行的四位玩家：`1e0nhardt(我)❤19 · 太易❤28 · …`（336 宽会省略，悬停看全） */
export function playersLineOf(m: MatchSummary): string {
  if (!m.players.length) return "玩家名单未读到";
  return m.players
    .map((p) => `${playerNameOf(p)}${p.me ? "(我)" : ""}❤${p.hp}`)
    .join(" · ");
}

/** 悬停里的完整名单（带策略 / 漏怪） */
export function playersTipOf(m: MatchSummary): string {
  if (!m.players.length) return "这份记录里没有玩家名单";
  return m.players
    .map(
      (p) =>
        `P${p.index} ${playerNameOf(p)}${p.me ? "（我）" : ""} · ${p.band || "策略未读到"} · ❤${p.hp} · 漏 ${p.leaks}`,
    )
    .join("\n");
}

/** 字节数：`345 KB` / `1.0 MB` */
export function sizeTextOf(bytes: number): string {
  if (!bytes || bytes < 0) return "";
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}

/** 标题行右侧：`共 4 局 · 1.0 MB`（一份都没有 → 空串，标题行不画） */
export function countTextOf(list: readonly MatchSummary[]): string {
  if (!list.length) return "";
  const bytes = list.reduce((n, m) => n + (m.size || 0), 0);
  const size = sizeTextOf(bytes);
  return size ? `共 ${list.length} 局 · ${size}` : `共 ${list.length} 局`;
}

/** 倒序：开始时间新的在前，同刻按文件名倒序（Rust 已经排过，这里防手抖 / 旧后端） */
export function sortMatches(list: readonly MatchSummary[]): MatchSummary[] {
  return [...list].sort(
    (a, b) => b.startedAt - a.startedAt || (a.file < b.file ? 1 : a.file > b.file ? -1 : 0),
  );
}

/**
 * 按天分组（保持传入顺序；列表是倒序的，所以天也是倒序）。
 *
 * 用 `startedAt`（没有就 `savedAt`）：跨零点的一局算在**开局那天**，
 * 与「这一局打了多久」对得上，不会因为结束时已经过了零点就跳到第二天的组里。
 */
export function groupByDay(list: readonly MatchSummary[], nowSec: number): MatchDay[] {
  const out: MatchDay[] = [];
  for (const m of list) {
    const key = dayKeyOf(m.startedAt || m.savedAt);
    const label = dayLabelOf(m.startedAt || m.savedAt, nowSec);
    const last = out[out.length - 1];
    if (last && last.key === key) last.items.push(m);
    else out.push({ key, label, items: [m] });
  }
  return out;
}

/** 一份记录打过几回合（`status.round` → 各玩家回合号最大值 → 0） */
export function maxRoundOf(records: Records | null | undefined, status?: LiveStatus | null): number {
  let max = status?.round ?? 0;
  for (const p of records?.players ?? []) {
    for (const r of p.rounds ?? []) {
      if (r.round > max) max = r.round;
    }
  }
  return max;
}

/**
 * 整局漏怪流水条数：**所有玩家所有回合相加**（与记录板上的「漏 N」同一口径）。
 *
 * ⚠️ 与结算那一拍的 `status.escaped` **不是一个量**：那个是最后一场联防里的漏怪数，
 * 这里是整局流水。历史一律用流水，才能和当时记录板上看到的数字对上。
 */
export function leaksOf(records: Records | null | undefined): number {
  const list = records?.players ?? [];
  const sum = list.reduce((n, p) => n + (p.escaped?.length ?? 0), 0);
  if (sum > 0) return sum;
  return records?.escapes?.length ?? 0;
}

/** 「自己」是 4 人里的哪一个：`records.selfIndex` → `scene` → `netScene` → 0 */
export function selfIndexOfMatch(file: MatchFile): number {
  const a = file.records?.selfIndex ?? 0;
  if (a > 0) return a;
  const b = file.scene?.selfIndex ?? 0;
  if (b > 0) return b;
  return file.netScene?.selfIndex ?? 0;
}

/**
 * 落盘那份 JSON → 卡片要的输入（`records` + `session` + 种子）。
 *
 * 会话的三个时间点与实时那份**同一个名字**（`startedAt` / `endedAt` / `phase`），
 * 所以 `sessionTextOf` / `sessionTipOf` 直接能用；`saved` 这里给 null
 * （路径只有 Rust 侧有，历史列表不画那条提示）。
 */
export function matchSourceOf(file: MatchFile): MatchSource {
  const records = file.records;
  return {
    records,
    session: {
      startedAt: file.startedAt ?? 0,
      endedAt: file.endedAt ?? 0,
      phase: file.phase ?? "",
      saved: null,
      seed: file.stageSeed ?? 0,
    },
    seed: file.stageSeed ?? 0,
    selfIndex: selfIndexOfMatch(file),
    maxRound: maxRoundOf(records, file.status),
    leaks: leaksOf(records),
  };
}

/** 悬停在文件名上：完整文件名 + 大小 + 修改时间 + 解析错误 */
export function fileTipOf(m: MatchSummary): string {
  const lines = [m.file, sizeTextOf(m.size) || "大小未知"];
  if (m.mtime) {
    const d = new Date(m.mtime);
    lines.push(`修改于 ${d.toLocaleString()}`);
  }
  if (m.parseError) lines.push(`读不了：${m.parseError}`);
  return lines.join("\n");
}

