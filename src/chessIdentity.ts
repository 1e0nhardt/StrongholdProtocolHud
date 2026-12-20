/**
 * 棋子身份（ADR-0211）的**纯内核**：棋子 id / 数字 ident → 干员（charId / 显示名 / 等阶 / 道具 / 精锐）。
 *
 * 身份由两份东西合成：静态棋子表（`charChesses` + `trapChesses` + 花名册）和**每玩家一份**的
 * 抓包 squad（自选棋子 → 真实干员，ADR-0115）。前者查不到 `charId` 时才用后者；
 * 普通棋子 / 道具一律以静态数据为准。
 *
 * 为什么自选位要按玩家：同一局里 P1 的自选 2 号与 P2 的自选 2 号可以是两个不同干员
 * （`NetPlayer.diy` 是每人一份），所以每个查法都带 `owner`（玩家序号 1~4；0 = 没有映射）。
 *
 * **不 import DOM / Tauri / config / 静态数据**（只 `import type` 数据形状），
 * `verify_hud.mjs` 能直接 import 它、喂 fixture 断行为。
 */
import type { CharChess, TrapChess } from "@kit/dataTypes";

/** 一枚棋子的身份条目（静态表 + 该玩家的 DIY 映射之后的结果） */
export interface ChessEntry {
  /** 真实干员 id（`char_*`）；不用自选位 / 映射不到时是 `null` */
  charId: string | null;
  /** 显示名：花名册名 → 棋子名 → 原 id */
  name: string;
  tier: number;
  /** 道具（装备 / 法术，来自 `trapChesses`） */
  item: boolean;
  /**
   * **一次性（消耗型）道具**：装备时销毁（博士投影 / 盟约之币 / 玩偶等）。
   *
   * 判据是静态数据里的 `itemType === "EQUIP" && trapDuration === 0`（游戏表的口径，本季 16 种基础道具）。
   * 干员恒为 false；未知 / 查不到的棋子也 false。
   */
  consume: boolean;
  /** 精锐态（`isGolden`） */
  golden: boolean;
}

export interface ChessIdentEntry {
  charId: string | null;
  name: string;
  golden: boolean;
  tier: number;
  /**
   * 是不是道具 / 法术棋子（`trapChesses`）。
   *
   * 商店货物（ADR-0232）里的数字 `chessIdentifier` 同时可能是干员和装备：
   * 干员 `identifier` 0..311、道具 312..427，两段不重叠，所以 ident 表要收两张表。
   */
  item: boolean;
}

export interface ChessResolver {
  /** 棋子字符串 id（布阵 / 记录的 `chessId`）→ 身份；未知 id 也返回条目（`charId: null`、名字 = 原 id） */
  chessById(chessId: string, owner: number): ChessEntry;
  /** 棋子数字 id（榜单 / `charOutput` 里的 `chessIdentifier`）→ 身份；未知 = `#ident` */
  chessByIdent(ident: number, owner: number): ChessIdentEntry;
  /** 干员 id → 花名册名字（没有 = `null`，不编名字） */
  charName(charId: string): string | null;
}

/** 只取本模块用得到的那几格；`NetPlayer` / 历史存档里的那份（字段可缺）都结构兼容 */
export interface ChessIdentityPlayer {
  index?: number;
  diy?: readonly { chessId?: string; charId?: string }[];
}

export interface ChessIdentityInput {
  charChesses: readonly CharChess[];
  trapChesses: readonly TrapChess[];
  operators: readonly { id: string; name: string }[];
  players: readonly ChessIdentityPlayer[];
}

/**
 * 自选位（DIY）的基名：squad 里是基础阶 `chess_char_5_diy1_a`，板上精英化后是 `_b`（ADR-0115）。
 * 当前数据里所有棋子 id 都以 `_a` / `_b` 结尾，所以 squad 侧与查询侧都去掉这一层再对。
 */
function diyBaseKey(chessId: string): string {
  return chessId.replace(/_[ab]$/, "");
}

/**
 * 用静态数据 + 本局/历史 `players[].diy` 创建一个棋子身份 resolver。
 *
 * 静态索引：`charChesses` + `trapChesses` 进按字符串 id 的表（`item` 标出道具）；
   * 数字 `identifier` 索引同时收 `charChesses` 与 `trapChesses`（两表 ident 不重叠）：
   * 榜单的 `chessIdentifier` 只来自干员表，但商店货物的 `chessIdentifier` 也可能是道具。
   * 花名册先填 `charName`，棋子表里的名字再覆盖（与之前的 `charNameById` 同优先级）。
 */
export function createChessResolver(input: ChessIdentityInput): ChessResolver {
  const { charChesses, trapChesses, operators, players } = input;

  /** 干员 id → 名字：花名册打底，棋子表里的名字覆盖上去（同一套写法两边一致） */
  const nameByCharId = new Map<string, string>();
  for (const op of operators) {
    if (op.id && op.name) nameByCharId.set(op.id, op.name);
  }

  const chessByIdMap = new Map<string, ChessEntry>();
  for (const c of charChesses) {
    chessByIdMap.set(c.chessId, {
      charId: c.charId ?? null,
      name: c.charName ?? c.chessId,
      tier: c.tier ?? 0,
      item: false,
      consume: false,
      golden: c.isGolden === true,
    });
    if (c.charId && c.charName) nameByCharId.set(c.charId, c.charName);
  }
  // 道具 / 装备 / 法术棋子（`chess_item_*`）也要一起索引；只查 charChesses 的话布阵里会退回裸 id
  for (const c of trapChesses) {
    chessByIdMap.set(c.chessId, {
      charId: c.charId ?? null,
      name: c.charName ?? c.chessId,
      tier: c.tier ?? 0,
      item: true,
      consume: c.itemType === "EQUIP" && c.trapDuration === 0,
      golden: c.isGolden === true,
    });
    if (c.charId && c.charName) nameByCharId.set(c.charId, c.charName);
  }

  /** 数字棋子 id → 静态条目（只收 `identifier` 是数字的；老产物没有这一格） */
  const identMap = new Map<
    number,
    { charId: string | null; name: string; tier: number; golden: boolean; chessId: string; item: boolean }
  >();
  for (const c of charChesses) {
    if (typeof c.identifier !== "number") continue;
    identMap.set(c.identifier, {
      charId: c.charId ?? null,
      name: c.charName ?? c.chessId,
      tier: c.tier ?? 0,
      golden: c.isGolden === true,
      chessId: c.chessId,
      item: false,
    });
  }
  for (const c of trapChesses) {
    if (typeof c.identifier !== "number") continue;
    identMap.set(c.identifier, {
      charId: c.charId ?? null,
      name: c.charName ?? c.chessId,
      tier: c.tier ?? 0,
      golden: c.isGolden === true,
      chessId: c.chessId,
      item: true,
    });
  }

  /** 每位玩家一份「自选位基名 → 真实干员」；同一基名后写的覆盖先写的 */
  const diyByPlayer = new Map<number, Map<string, string>>();
  for (const p of players) {
    const index = p.index ?? 0;
    if (index <= 0) continue;
    let m = diyByPlayer.get(index);
    for (const d of p.diy ?? []) {
      if (!d.chessId || !d.charId) continue;
      if (!m) {
        m = new Map();
        diyByPlayer.set(index, m);
      }
      m.set(diyBaseKey(d.chessId), d.charId);
    }
  }

  const diyOf = (chessId: string, owner: number): string | null =>
    owner > 0 ? diyByPlayer.get(owner)?.get(diyBaseKey(chessId)) ?? null : null;

  /** 显示名回退链：花名册名 → 棋子名 → 原 id */
  const displayName = (charId: string | null, fallback: string): string =>
    (charId && nameByCharId.get(charId)) || fallback;

  return {
    chessById(chessId, owner) {
      const hit = chessByIdMap.get(chessId);
      // 静态 `charId` 有值就以静态数据为准；只有空壳（自选位）才按该玩家的 squad 补
      let charId = hit?.charId ?? null;
      if (!charId) charId = diyOf(chessId, owner);
      return {
        charId,
        name: displayName(charId, hit?.name ?? chessId),
        tier: hit?.tier ?? 0,
        item: hit?.item ?? false,
        consume: hit?.consume ?? false,
        golden: hit?.golden ?? false,
      };
    },
    chessByIdent(ident, owner) {
      const c = identMap.get(ident);
      if (!c) return { charId: null, name: `#${ident}`, golden: false, tier: 0, item: false };
      let charId = c.charId;
      if (!charId) charId = diyOf(c.chessId, owner);
      return {
        charId,
        name: displayName(charId, c.name || `#${ident}`),
        golden: c.golden,
        tier: c.tier,
        item: c.item,
      };
    },
    charName(charId) {
      return nameByCharId.get(charId) ?? null;
    },
  };
}
