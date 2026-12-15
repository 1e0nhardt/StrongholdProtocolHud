/**
 * **内存转储（临时）** 的纯内核（ADR-0049）。
 *
 * 用户 2026-11-24：「添加一个临时的 debug 组件将内存中读到的东西都以结构化文本的形式显示」。
 * 所以这里不画卡片、不做取舍：把 `rounds_state` 推过来的那一份 `LiveRounds` **原样**摊成
 * 等宽文本 —— 地址、实例 id、读不到的 `-1`、空列表全留着，出 bug 时当证据用。
 * （唯一被翻译的是站位：`@上` / `@备` / `@?`，原值在 `app.log` 的 `[prep-pos]` 里，见 `posTag`。）
 *
 * 三条口径：
 *   ① **不查表也能看**：id 旁边跟一个人话名（查不到就只写 id），绝不因为查不到就省略；
 *   ② **缺数据要看得见**：`-1` / `null` / `[]` 原样写出来（HUD 其它地方是「宁可不画」，
 *      这里是「必须看见」，两者不冲突：这块是给排查用的）；
 *   ③ **纯函数**：不吃时间、不读配置、不 fetch —— `verify_hud` 直接对拍字符串。
 */
import type { LiveBounty, LiveRounds, NetState, Records } from "./liveRounds";
import type { RecLook } from "./hudRecords";
import { EMPTY_LOOK } from "./hudRecords";
import type { ChessResolver } from "./chessIdentity";
import { expectedOfRound, fmtCountdown, phaseLabelOf } from "./liveRounds";

/** 一张出怪卡片在界面上的样子（`hudStatus.roundCardsOf` 的结果里挑几项） */
export interface DebugCard {
  name: string;
  /** 特训 / 首领 / 精英 / 普通 / 其他 */
  kind: string;
  /** 卡片上显示的那个数（公式优先） */
  count: number;
  /** 内存里的数（对账用） */
  liveCount: number | null;
  /** `formula` / `live` */
  src: string;
}

/**
 * 覆盖层那三张机位单应的键（ADR-0139）；`null` = 当前这一档视角**没有**对应单应。
 */
export type PhaseKey = "prep_shop_closed" | "prep_shop_open" | "battle";

/** 相位是凭什么定下来的（ADR-0139 §4 的判定顺序） */
export type PhaseSource = "posType" | "state" | "fallback";

/** 相位 → 人话（与机位那排按钮同一套叫法） */
export const PHASE_TEXT: Record<PhaseKey, string> = {
  prep_shop_closed: "商店关",
  prep_shop_open: "商店开",
  battle: "作战",
};

/**
 * 相机 / 相位那一段（ADR-0139）：覆盖层这一帧用哪张单应、凭什么定的。
 *
 * 三行就够判断「为什么线歪了 / 为什么没画」：档位（游戏自己报的视角 + 枚举名）、判定来源、
 * 位姿与读数年龄。解析投影只依赖「档位 → m_option」和位姿，不再有相位 / 单应。
 */
export interface DebugCamera {
  /** `PositionType` 序数（插件 `+0x3C`）；`null` = 还没读到 */
  posType: number | null;
  /** 序数 → 中文视角名（由界面那张组表算，不在这里重复一份） */
  posTypeName: string;
  phase: PhaseKey | null;
  from: PhaseSource;
  pose: [number, number, number] | null;
  ageMs: number | null;
  /** 超过这个年龄的位姿不作为判定依据（ADR-0125） */
  staleMs: number;
}

export interface DebugDumpInput {
  live: LiveRounds | null;
  /** 当前毫秒（倒计时用；传进来而不是内部取，函数才是纯的） */
  now: number;
  /** 界面已经算好的模式名（「m10」这种） */
  mode?: string;
  /**
   * 从看板撤下来的那一行「四段头」：`终极模拟 · 第 3 回合 · 2 备战 · 1:59`
   * （用户 2026-12-06：那一行不要了，搬到转储里）
   */
  head?: string;
  /** 本回合的出怪卡片 */
  cards?: DebugCard[];
  /** 被删掉的那一行「实机状态」的文本（阶段 / 回合 / 倒计时 / 生命 / 自战） */
  statusText?: string;
  /** id → 人话（盟约 / 策略 / 敌人）；不传就只写 id */
  look?: RecLook;
  /** 棋子身份（含每玩家 DIY，ADR-0211）；不传时棋子名写原 id / 「查不到」 */
  chess?: ChessResolver;
  /** 自战应出的悬赏部分：这一回合的悬赏怪只数区间（`mapModel.bountyExtraOfRound`；不在悬赏档就不传） */
  selfExpected?: { min: number; max: number; note?: string };
  /**
   * **本局战场**（`#01`~`#12`）：`isMemory` = 内存里读 `LevelData.levelId` 得到的（ADR-0044 §9），
   * 否则是「本局页识别」写进 `HudRun.battlefieldNo` 的那一份。阅读型用户可以靠底图认，
   * 但**文本里也要写一行** —— 这段是要整段复制出去贴问题的。
   */
  battlefield?: {
    no: string | null;
    label: string | null;
    /** `net` = 抓包 `300.stageId`（ADR-0059）· `memory` = 内存 `LevelData` · `record` = 记录板里的遗留字段 */
    source: "net" | "memory" | "record" | null;
    /** 识别那份的编号（与 `no` 不一致时写出来） */
    ocrNo?: string | null;
  };
  /**
   * **网络旁路**（ADR-0059）：`300` 那批开局常量 + 抓包自身的计数。
   *
   * 与 `live.scene`（内存读的）**分开写**：两条线互不依赖，对不上时正是要看的证据。
   * 不传 = 老后端 / 浏览器预览，这一段不出现。
   */
  net?: NetState | null;
  /**
   * 调 `net_state` 失败的原因（老后端没重编 / 浏览器预览）。
   *
   * 为什么要单独一格：`net` 为 `null` 有两种完全不同的含义 —— 「命令还不存在」和
   * 「命令在、但还没抓到 `300`」。只写一句「还没接上」会让人去查错地方（2026-11-27 实机踩到）。
   */
  netError?: string;
  /**
   * **相机 / 相位**（ADR-0139）：覆盖层这一帧用哪张单应、凭什么定的。
   * 不传 = 还没调过探针（浏览器预览 / 刚启动），这一段写「——」。
   */
  camera?: DebugCamera | null;
}

const tick = (n: number | null | undefined) => (typeof n === "number" ? String(n) : "—");
const pad = (s: string, w: number) => (s.length >= w ? s : s + " ".repeat(w - s.length));
const padL = (s: string, w: number) => (s.length >= w ? s : " ".repeat(w - s.length) + s);
/** 视觉宽度：CJK / 全角标点算 2 列，其余 1 列（`<pre>` 里就这么占位） */
function widthOf(s: string): number {
  let w = 0;
  for (const ch of s) w += /[\u1100-\u115F\u2E80-\uA4CF\uAC00-\uD7A3\uF900-\uFAFF\uFE30-\uFE4F\uFF00-\uFF60\uFFE0-\uFFE6]/.test(ch) ? 2 : 1;
  return w;
}

/** 把 `a · b · c` 这种一行按视觉宽度折成多行（贪心，分隔符保留在行尾） */
function wrapDots(text: string, width = 34): string[] {
  const parts = text.split(" · ");
  const lines: string[] = [];
  let cur = "";
  for (const p of parts) {
    const next = cur ? `${cur} · ${p}` : p;
    if (cur && widthOf(next) > width) {
      lines.push(cur + " ·");
      cur = p;
    } else {
      cur = next;
    }
  }
  if (cur) lines.push(cur);
  return lines.length ? lines : [text];
}

const stamp = (ms: number) => {
  const d = new Date(ms);
  const p = (n: number) => String(n).padStart(2, "0");
  return `${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}`;
};

/** 一行「键 值」，值前面统一缩进（键太长时也至少留一个空格，别粘成一坨） */
function kv(out: string[], depth: number, key: string, value: string): void {
  out.push(`${"  ".repeat(depth)}${pad(`${key} `, Math.max(12 - depth * 2, 6))}${value}`);
}

/** 一个列表的标题行 + 空列表也要写出来 */
function list(out: string[], depth: number, title: string, items: string[], empty = "（空）"): void {
  out.push(`${"  ".repeat(depth)}${title}  ${items.length} 条`);
  if (!items.length) out.push(`${"  ".repeat(depth + 1)}${empty}`);
  for (const it of items) out.push(`${"  ".repeat(depth + 1)}${it}`);
}

/**
 * 站位那一格：`@上` = 上阵、`@备` = 备战区、`@?` = 没读到（ADR-0107）。
 *
 * 原值（实机 `262152` 这种 `(行 << 16) | 列` 的网格坐标）**不进转储**：对人没有意义，
 * 而且一格宽 4 个字符就能说完「在不在场上」。要抓原值看存档里的 `chess[].pos`。
 */
function posTag(c: { pos: number; posKnown?: boolean }): string {
  if (c.posKnown !== true) return "@?";
  return c.pos > 0 ? "@上" : "@备";
}

function chessLine(
  c: { id: string; pos: number; posKnown?: boolean; kind: number; inst?: number; carrier?: number; carrierId?: string },
  chess: ChessResolver | undefined,
  owner: number,
): string {
  const hit = chess?.chessById(c.id, owner);
  const name = hit?.name ? `${hit.name}` : "（查不到）";
  const tier = hit?.tier ? ` ${hit.tier}阶` : "";
  const pos = posTag(c);
  // `inst` 是本场实例 id：没有它就分不出「同一张卡上了两只」——缺了要看得见，不是静默省掉
  const inst = typeof c.inst === "number" ? String(c.inst) : "—";
  // 336 宽的一行只放得下 ~49 个西文字符，所以：id 一列、名字一列，`#实例 @站位 k类型` 挂在后面
  // `道具` = 装备 / 法术棋子（`chess_item_*`，名字来自 `trapChesses`）；
  // 道具后面再写**装在哪**：`→ 干员实例` 或 `· 备战区`（`CharChess.equipSlots` 读出来的）
  const item = hit?.item
    ? c.carrier && c.carrier > 0
      ? ` 道具→${c.carrier}`
      : " 道具·备战区"
    : "";
  return `${pad(c.id, 19)} ${pad(name + tier, 9)} inst=${padL(inst, 3)} ${padL(pos, 4)} k${c.kind}${item}`;
}

/**
 * `▌本回合悬赏 / 自战排期` 那一段（ADR-0048 §9）。
 *
 * 这里**必须有数**：应出、悬赏额外几只、已经生效的效果、机变候选 —— 全是游戏自己算的。
 * 读不到就写「没读到」而不是 0（宁可不画，不许假装）。
 */
function bountyLines(out: string[], b: LiveBounty | null, look: RecLook): void {
  if (!b) {
    out.push("▌本回合悬赏 / 自战排期  ——（没读到：selfBattleInfo 与链上 SelfBattleData 都空）");
    return;
  }
  out.push(
    `▌本回合悬赏 / 自战排期  ${b.addr || "0x0"}  来源 ${b.src || "—"}  ` +
      `应出 ${b.total} 只 · 悬赏额外 ${b.extraTotal} 只`,
  );
  const envLine = (e: { enemyId: string; action: number; count: number }) =>
    `${padL(String(e.action), 2)} ${pad(e.enemyId, 26)} ×${e.count}  ${look.enemy(e.enemyId)}`;
  list(out, 1, "本回合排期", b.enemies.map(envLine));
  list(out, 1, "因悬赏额外加的", b.extra.map(envLine));
  list(out, 1, "已生效悬赏效果", b.effects);
  if (b.sp) {
    out.push(
      `  机变  spId=${b.sp.spId ?? "—"}  轮到第 ${b.sp.curr} 位  截止 ${b.sp.finTs}`,
    );
    list(
      out,
      2,
      `候选 ${b.sp.options.length} 个`,
      b.sp.options.map((o) => `${pad(o.unitId, 26)} slot ${o.slotId}  ${o.price} 费`),
    );
  } else {
    out.push("  机变  ——（不在选卡阶段）");
  }
}

function recordsLines(
  out: string[],
  rec: Records | null,
  look: RecLook,
  chess: ChessResolver | undefined,
): void {
  if (!rec) {
    out.push("▌对局记录  ——（还没读到）");
    return;
  }
  out.push(`▌对局记录  seed=${rec.selfIndex}  玩家 ${rec.players.length} 位  漏怪流水 ${rec.escapes.length} 条`);
  for (const p of rec.players) {
    const bandName = p.band ? look.band(p.band)?.name : null;
    const band = p.band ? `${p.band}${bandName ? `（${bandName}）` : ""}` : "—";
    // 玩家头分两行：336 宽放不下一整行「昵称 + 策略 + 生命 + 商店 + 三个计数」
    out.push(`  玩家 ${p.index}  ${p.name ?? "（昵称没读到）"}  生命 ${p.hp}  商店 ${p.shopLv}`);
    out.push(`    策略 ${band}`);
    out.push(`    布阵 ${p.chess.length} 枚 · 盟约 ${p.bonds.length} 条 · 历史 ${p.rounds.length} 回合`);
    list(out, 2, "当前布阵", p.chess.map((c) => chessLine(c, chess, p.index)));
    list(out, 2, "当前盟约", p.bonds.map((b) => `${pad(b.id, 18)}${pad(look.bond(b.id)?.name ?? "（查不到）", 10)}${b.stack} 人${b.chars ? " 达标" : ""}${b.active ? " 激活" : ""}`));
    if (!p.rounds.length) {
      out.push("    每回合历史  （空）");
    } else {
      out.push(`    每回合历史  ${p.rounds.length} 回合`);
      for (const r of [...p.rounds].sort((a, b) => a.round - b.round)) {
        const names = r.chess.map((c) => {
          const n = chess?.chessById(c.id, p.index).name ?? c.id;
          const inst = typeof c.inst === "number" ? c.inst : "—";
          return `${n}${posTag(c)}#${inst}`;
        });
        const bonds = r.bonds.filter((b) => b.stack > 0).map((b) => `${look.bond(b.id)?.name ?? b.id}${b.stack}`);
        out.push(`    R${padL(String(r.round), 2)}  ${padL(String(r.chess.length), 2)} 枚  ${names.join(" ") || "—"}`);
        out.push(`         盟约 ${bonds.join(" ") || "—"}`);
      }
    }
    list(
      out,
      2,
      "漏怪",
      p.escaped.map((e) => `R${padL(String(e.round), 2)} ${pad(e.enemy, 20)} ${look.enemy(e.enemy)}${e.token ? "（召唤物）" : ""}`),
    );
  }
  list(
    out,
    0,
    "整局漏怪流水",
    rec.escapes.map((e) => `R${padL(String(e.round), 2)} P${e.owner} ${pad(e.enemy, 20)} ${look.enemy(e.enemy)}${e.token ? "（召唤物）" : ""}`),
  );
  // 悬赏归属（谁因悬赏多了什么怪）：这是「谁选了哪个悬赏」的唯一可读证据，排查时必须看见
  list(
    out,
    0,
    "悬赏归属",
    (rec.bounties ?? []).map(
      (b) => `R${padL(String(b.round), 2)} P${b.owner} ${pad(b.enemyId, 26)} ×${b.count} ${look.enemy(b.enemyId)}`,
    ),
  );
}

/**
 * 相机那一段（ADR-0172）：覆盖层改解析投影后，这里只报「解析投影的输入」。
 *
 * 相位 / 单应那套（ADR-0139 的「这一帧为什么用这张单应」）已随旧链路删除；
 * 档位仍然有用 —— 解析投影要按它查 `m_option[posType]`。
 */
function cameraLines(out: string[], cam: DebugCamera): void {
  out.push("▌相机");
  kv(out, 1, "档位", cam.posType == null ? "—（还没读到）" : `${cam.posType}  ${cam.posTypeName}`);
  if (!cam.pose) {
    kv(out, 1, "位姿", "——（还没读到）");
    return;
  }
  const stale = cam.ageMs != null && cam.ageMs > cam.staleMs;
  const age = cam.ageMs == null ? "年龄未知" : `${cam.ageMs} ms`;
  kv(
    out,
    1,
    "位姿",
    `${cam.pose.map((n) => n.toFixed(2)).join(", ")}  读数 ${age}${stale ? "（太旧）" : ""}`,
  );
}

/**
 * 把这一拍读到的东西摊成结构化文本。
 *
 * 顺序 = 从「这是哪一局」到「这一拍具体读到什么」：见 `docs/adr/0049` §2。
 */
export function dumpOf(input: DebugDumpInput): string {
  const { live, now } = input;
  const look = input.look ?? EMPTY_LOOK;
  const selfExpected = input.selfExpected;
  const out: string[] = [];

  out.push(`卫戍协议HUD · 内存转储（临时）  ${stamp(now)}`);
  if (!live) {
    out.push("");
    out.push("—— 还没有任何一份内存数据（HUD 没连上 / 没提权 / 不在对局里）——");
    return out.join("\n");
  }

  out.push(`阶段 ${live.phase}  线程 ${live.running ? "跑着" : "停了"}  提权 ${live.elevated ? "是" : "**否**"}  pid ${tick(live.pid)}`);
  out.push(`扫堆 ${live.scannedMs} ms  对象组 ${live.classAddr ?? "—"}  排期 ${Object.keys(live.rounds).length} 个回合`);
  if (input.mode) out.push(`模式 ${input.mode}`);
  if (input.head) out.push(`看板头 ${input.head}`);
  if (live.error) out.push(`error  ${live.error}`);
  if (live.note) out.push(`note   ${live.note}`);

  const st = live.status ?? null;
  out.push("");
  const sess = live.session ?? null;
  out.push("▌对局会话");
  if (sess) {
    // 种子（`SceneGameData.stageSeed`）：复现一局要它，所以跟着会话一起摊出来
    out.push(`  种子 ${sess.seed ? String(sess.seed) : "—（还没读到）"}`);
    const full = (sec: number) => (sec > 0 ? new Date(sec * 1000).toLocaleString() : "—");
    out.push(`  开始 ${full(sess.startedAt)}  结束 ${full(sess.endedAt)}`);
    out.push(`  阶段 ${sess.phase || "—"}`);
    out.push(`  结算记录 ${sess.saved ?? "（还没落盘）"}`);
  } else {
    out.push("  ——（还没读到这一局的会话）");
  }

  out.push("▌实机状态行");
  if (input.statusText) {
    for (const line of wrapDots(input.statusText)) out.push(`  ${line}`);
  } else {
    out.push("  ——（没有战场状态）");
  }
  if (st) {
    out.push(
      `  阶段 ${st.state}（${phaseLabelOf(st.state)}）  回合 ${st.round}  倒计时 ${fmtCountdown(
        st.forceEnd ? Math.max(0, st.forceEnd - now / 1000) : NaN,
      )}`,
    );
    out.push(
      `  forceEnd ${st.forceEnd}  地址 ${st.addr}  来源 ${st.chain ? "指针链" : "扫堆"}`
    );
    // 自战「应出」：**内存优先**（ADR-0048 §9）—— `live.bounty.total` 是服务端按这一回合
    // 实际要下的怪逐条数出来的（排期 + 悬赏已经合并），读不到才退回「排期 Σ + 悬赏档」。
    // 悬赏档不是定值（R3/R4/R9 +1、R11 +0~+1），所以兜底那一路只能显示**区间**。
    const exp = expectedOfRound(live, st.round, selfExpected ?? { min: 0, max: 0 });
    const bountyTxt =
      exp.src === "memory"
        ? `本回合内存排期 ${exp.memTotal}`
        : exp.bountyMax === 0
          ? `排期 Σ ${exp.schedule}`
          : exp.bountyMin === exp.bountyMax
            ? `排期 Σ ${exp.schedule} + 悬赏 ${exp.bountyMin}${selfExpected?.note ? `（${selfExpected.note}）` : ""}`
            : `排期 Σ ${exp.schedule} + 悬赏 ${exp.bountyMin}~${exp.bountyMax}（可能不来）`;
    const totalTxt =
      exp.totalMin === exp.totalMax ? `${exp.totalMax}` : `${exp.totalMin}~${exp.totalMax}`;
    const killedTxt =
      st.selfKilled === 0 && st.selfEscaped === 0
        ? "已杀/已漏 未读到"
        : `已杀 ${st.selfKilled} / 已漏 ${st.selfEscaped}`;
    out.push(
      `  联防漏怪 ${st.escaped}  自战 应出 ${totalTxt}（${bountyTxt}）· ${killedTxt}`,
    );
    list(
      out,
      1,
      "运行时玩家",
      st.players.map(
        (p) => `P${p.uid} 生命 ${padL(String(p.hp), 3)} 商店 ${p.shopLv} state ${p.state}${p.finish ? " 出局" : ""}${p.connect ? "" : " **断线**"}`,

      ),
    );
  }

  const scene = live.scene ?? null;
  out.push("");
  {
    const bf = input.battlefield;
    const no = bf?.no ?? null;
    // 文案要短：这一行在 336px 的等宽区里最多 ~49 列（长的那套解释在 ADR-0044 §9 与组件悬停里）
    const src =
      bf?.source === "net"
        ? "抓包·300"
        : bf?.source === "memory"
          ? "内存（关卡）"
          : bf?.source === "record"
            ? "记录板·遗留"
            : "";
    const label = bf?.label ? `${bf.label}${no && bf.label.includes(no) ? "" : `（#${no}）`}` : no ? `#${no}` : "";
    const warn = bf?.ocrNo && no && bf.ocrNo !== no ? `  ·  记录板 #${bf.ocrNo}（不一致）` : "";
    out.push(
      no ? `▌本局战场  ${label}${src ? `  ${src}` : ""}${warn}` : "▌本局战场  ——（还没读到：内存 `LevelData` / 本局页识别都没有）",
    );
  }
  if (scene) {
    out.push(`▌本局场景  ${scene.addr}`);
    kv(out, 1, "modeId", scene.modeId ?? "—");
    kv(out, 1, "selfIndex", String(scene.selfIndex));
    kv(out, 1, "stageSeed", String(scene.stageSeed));
    kv(out, 1, "bossId", `${scene.bossId ?? "—"}${scene.bossId ? `（${look.enemy(scene.bossId)}）` : ""}`);
    kv(out, 1, "hiddenBossId", `${scene.hiddenBossId ?? "—"}${scene.hiddenBossId ? `（${look.enemy(scene.hiddenBossId)}）` : ""}`);
    list(
      out,
      1,
      "禁用盟约",
      scene.bannedBonds.map((id) => `${pad(id, 26)}${look.bond(id)?.name ?? "（查不到）"}`),
    );
  } else {
    out.push("▌本局场景  ——（还没读到 SceneGameData）");
  }

  // 相机（ADR-0172）：紧挨着「本局场景」—— 覆盖层画得对不对，先看这几行
  out.push("");
  if (input.camera) cameraLines(out, input.camera);
  else out.push("▌相机  ——（还没调过相机探针）");

  // 网络旁路（ADR-0059）：`300` 那批开局常量 + 抓包自身计数。
  // 与上面「本局场景」（内存）分开写：两条线互不依赖，对不上时正是要看的证据。
  out.push("");
  if (input.net) {
    const n = input.net;
    const sc = n.scene;
    out.push(
      `▌网络旁路  ${n.running ? "抓包中" : "停"}  ·  包 ${n.stats.pkts}  ·  流 ${n.stats.streams}  ·  认出 ${n.stats.ours}  ·  帧 ${n.stats.frames}  ·  300×${n.stats.syncs}`,
    );
    // 绑了哪几张网卡：本机多网卡，绑错一张就整局收不到
    if (n.stats.bound) out.push(`  绑的网卡  ${n.stats.bound}`);
    // 端口会变（6101 / 6001 都见过）：把认到的那条流写出来，排查时不用猜
    if (n.stats.lastStream) out.push(`  认到的流  ${n.stats.lastStream}`);
    if (n.stats.lastError) out.push(`  ✗ ${n.stats.lastError}`);
    if (!sc) {
      out.push("  还没有 300（进局 / 重连时服务端才发一次）");
    } else {
      const age = Math.max(0, Math.round(input.now / 1000 - sc.gotAt));
      kv(out, 1, "modeId", sc.modeId || "—");
      kv(out, 1, "stageId", sc.stageId || "—");
      kv(out, 1, "bossId", `${sc.bossId}${sc.bossId ? `（${look.enemy(sc.bossId)}）` : ""}`);
      kv(out, 1, "hiddenBossId", `${sc.hiddenBossId}${sc.hiddenBossId ? `（${look.enemy(sc.hiddenBossId)}）` : ""}`);
      kv(out, 1, "stageSeed", String(sc.stageSeed));
      kv(out, 1, "selfIndex", String(sc.selfIndex));
      kv(out, 1, "enemyTypes", sc.enemyTypes.join(" / ") || "—");
      kv(out, 1, "收到于", `${age} 秒前`);
      list(
        out,
        1,
        "禁用盟约",
        sc.bannedBonds.map((id) => `${pad(id, 26)}${look.bond(id)?.name ?? "（查不到）"}`),
      );
      for (const p of sc.players) {
        const self = p.index === sc.selfIndex ? "  ← 自己" : "";
        out.push(`  P${p.index}  ${p.nick || "（没读到）"}  策略 ${p.bandId || "—"}  uid ${p.uid}${self}`);
        // 每人一份「某盟约下禁了哪些棋子」—— 这就是用户 2026-09-28 要的「禁用干员」，
        // 以前只能从禁用的盟约反推，现在服务端直给。这里只数枚数（id→干员名留给界面查）。
        const units = p.bannedUnits
          .map((u) => `${u.bondId}(${u.chessIdentifiers.length})`)
          .join("  ");
        out.push(`     禁用干员  ${units}`);
      }
    }
  } else if (input.netError) {
    // 命令调不通（典型是 app 还是旧二进制 —— `pnpm app` 不编 Rust，要 `pnpm app:rust`）
    out.push(`▌网络旁路  —— 命令调不通：${input.netError}`);
  } else {
    out.push("▌网络旁路  —— 还没拉到状态（挂载后 2 秒内会拉一次）");
  }

  out.push("");
  bountyLines(out, live.bounty ?? null, look);

  out.push("");
  recordsLines(out, live.records ?? null, look, input.chess);

  out.push("");
  if (input.cards && input.cards.length) {
    list(
      out,
      0,
      "本回合出怪卡片",
      input.cards.map(
        (c) =>
          `${pad(c.name, 12)}${pad(c.kind, 4)} ×${padL(String(c.count), 3)} ${c.src === "formula" ? "公式" : "内存"}` +
          `${c.liveCount === null ? "" : ` · 内存 ×${c.liveCount}`}`,
      ),
    );
  } else {
    out.push("本回合出怪卡片  0 张");
  }

  // 敌人四维的内存读数**不在转储里展开**（ADR-0101）：原始读数只写 `enemy-stats/*.jsonl`，
  // 界面上只在对不上图鉴 × 加成时留一行 `app.log`（`hudStatus.enemyStatAnomalyOf`）。

  out.push("");
  const rounds = Object.keys(live.rounds).sort((a, b) => Number(a) - Number(b));
  out.push(`▌出怪排期  ${rounds.length} 个回合`);
  for (const r of rounds) {
    const items = live.rounds[r] ?? [];
    const text = items
      .map((e) => `${look.enemy(e.key)}×${e.count}(t${e.type}a${e.action})`)
      .join("  ");
    out.push(`  R${padL(r, 2)}  ${padL(String(items.length), 2)} 条  ${text || "—"}`);
  }

  return out.join("\n");
}


