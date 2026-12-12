// 「卫戍协议 HUD」的本局状态与派生口径（纯内核：不碰 DOM / Tauri / 配置 / 数据加载）。
//
// 为什么单独一个文件：HUD 是**手动记录板**（`docs/adr/0037`）——本局敌人 / 禁用盟约 /
// 每回合出了哪类特训敌人，账全是用户点出来的；「识别」只负责**开局就定死**的那几项
// （首领 / 3 类特训 / 禁用盟约 / 战场 / 悬赏候选，见 ADR-0038 / ADR-0040），回合记账它一律不碰。
// 于是「这类记了几次、还剩几个回合、能不能再记」这些算术必须有一份可对拍的口径，不能散在组件里：
//   ① 组件只负责画，判据在这里；
//   ② `scripts/verify_hud.mjs` 直接跑这份内核 + 真实数据，逐条钉住。
//
// 口径来源：
//   · 特训类型 = `autochess_enemies.json` 的 `enemyTypeDatas` 里 `involveRandom` 的那些
//     （`SPECIAL` 是「特异」，不参与随机池，`involveRandom = false`）；
//   · 每类占几个回合 = `specialEnemyRandomTypeDict[type].count`（本季是 3；`SPECIAL` 是 -1，
//     正因为 -1 才必须按 `involveRandom` 过滤，不能拿 count 判断）；
//   · 本局抽 3 类（`specialEnemyNum`），每回合随机挑一个特训敌人出场 —— 所以「这一回合出了
//     哪一类」只能由用户点，客户端不会提前告诉任何人。

import type { AutochessEnemiesFile, AutochessStageImagesFile, Bond } from "@kit/dataTypes";
import {
  HIDDEN_SPAWN_ENEMY_KEYS,
  TEMPLATE_SLOT_MEANING,
  type MapLevel,
  type SlotKind,
  type WaveMotion,
} from "@kit/mapModel";
import { bondGroupOf } from "@kit/bondModel";
import { compareEnemyIndex } from "@kit/utils";

/** 一局手动记录板。开局确定的那几项可以由「识别」填（ADR-0038），**回合记账永远手动**。 */
export interface HudRun {
  /** 当前回合（1–13 普通回合，14/15 首领关） */
  round: number;
  /** 本局首领（`boss_1`…`boss_17`；未选是 null） */
  bossId: string | null;
  /**
   * 本局**战场**（`#01`~`#12` → 地形 `m01`~`m12`；未选是 null）。
   * 和首领 / 禁用盟约一样是**开局确定**的：它决定详情卡里那张实机战场底图（见 `docs/adr/0037` §6c）。
   */
  battlefieldNo: string | null;
  /** 本局抽中的特训类型（8 选 3，键是 `EnemyType.type`） */
  enemyTypes: string[];
  /** 本局**禁用**的盟约（`bondId`）；其余即「可用」—— HUD 只显示可用的那部分 */
  bannedBonds: string[];
  /**
   * 最近一次识别到的**悬赏候选**（`autochess_bounties.json` 的载荷键，按屏上位置排）。
   *
   * 这一屏是限时选择（机变「悬赏决策」），HUD 只是把 6 张卡摆出来让人对比：
   * 谁跟谁一档、几金、打几场、飞不飞、进场走哪条线。**选哪张仍然由用户点**
   * （HUD 不知道你最后选了谁，屏上也没有「已选」标记）。
   */
  bountyKeys: string[];
  /**
   * 这一局排期的指纹（`liveRounds.battleSignatureOf`：15 个回合各是哪一类，按顺序拼起来）。
   *
   * 为什么记在**配置**里而不是组件内存里：悬赏候选这类「本局的东西」换一局就该清空 ——
   * 而「换了一局」这件事只有排期指纹说得清（ADR-0042）。指纹存下来，重启 App 再打开 HUD
   * 仍然是同一局，手记不会被误清；真的换了局，指纹一变就清。
   * 旧配置里没有这个键 → 空串（第一次认到完整排期就当作「新的一局」）。
   */
  battleSig?: string;
}

export const HUD_FIRST_ROUND = 1;
/** 最后一个普通回合（回合 14 / 15 是首领关，另有 `HUD_LAST_BOSS_ROUND`） */
export const HUD_LAST_ROUND = 13;
export const HUD_LAST_BOSS_ROUND = 15;
/** 一局抽几类特训敌人（`specialEnemyNum`） */
export const PICKED_ENEMY_TYPES = 3;
/**
 * 固定的第 4 个计数器：「特异」（`SPECIAL`）。它**不参与随机池**，而是每局都在，
 * 占 **6 个回合槽**（用户 2026-11-20 的口径：「特训敌人计数器是三类各回合 + 特异 6 回合」）。
 *
 * ⚠️ 这个 6 **不在数据里**：`specialEnemyRandomTypeDict.SPECIAL` 的 `count` 是 **-1**，
 * 那是「不参与随机抽取」的标记，不是回合数。6 是「总回合槽 − 3 类 × 3」算出来的
 * （15 − 9），`HUD_SLOTS_TOTAL` 会把这条恒等式钉住 —— 以后赛季回合数变了，这里跟着对账。
 */
export const SPECIAL_ENEMY_TYPE = "SPECIAL";
export const SPECIAL_SLOTS = 6;
/** 一局的特训回合槽总数：3 类 × 3 + 特异 6 = 15 = 回合 1–15 的每一格都有特训 */
export const HUD_SLOTS_TOTAL = PICKED_ENEMY_TYPES * 3 + SPECIAL_SLOTS;

/**
 * 把配置 / Rust 快照里读来的东西收成一份 `HudRun`。
 *
 * 2026-11-24（ADR-0046）：手记下线，`roundMarks` 不再是 `HudRun` 的字段 —— 旧配置里还留着它，
 * 这里**明确丢掉**，否则它会跟着下一次 `persist()` 一直写回去，看着像还有人在用。
 */
export function normalizeHudRun(raw: unknown): HudRun {
  const base = emptyHudRun();
  if (!raw || typeof raw !== "object") return base;
  const o = raw as Record<string, unknown>;
  const str = (v: unknown) => (typeof v === "string" ? v : null);
  const list = (v: unknown) =>
    Array.isArray(v) ? v.filter((x): x is string => typeof x === "string") : [];
  return {
    round: typeof o.round === "number" ? clampRound(o.round) : base.round,
    bossId: str(o.bossId),
    battlefieldNo: str(o.battlefieldNo),
    enemyTypes: list(o.enemyTypes),
    bannedBonds: list(o.bannedBonds),
    bountyKeys: list(o.bountyKeys),
    battleSig: typeof o.battleSig === "string" ? o.battleSig : base.battleSig,
  };
}

/** 一局的初始状态：第 1 回合、什么都没记。 */
export function emptyHudRun(): HudRun {
  return {
    round: HUD_FIRST_ROUND,
    bossId: null,
    battlefieldNo: null,
    enemyTypes: [],
    bannedBonds: [],
    bountyKeys: [],
    battleSig: "",
  };
}

export function isBossRound(round: number): boolean {
  return round > HUD_LAST_ROUND;
}

/** 回合上下界（首领关只到 15）。 */
export function clampRound(round: number): number {
  if (!Number.isFinite(round)) return HUD_FIRST_ROUND;
  return Math.min(HUD_LAST_BOSS_ROUND, Math.max(HUD_FIRST_ROUND, Math.round(round)));
}

/** 随机池里的一类特训敌人（HUD 的「本局特训」候选）。 */
export interface EnemyTypeOption {
  /** `EnemyType.type`（`FLY` / `TIMES` / …） */
  type: string;
  /** 游戏文案「特训敌人·飞行」 */
  name: string;
  /** 去掉「特训敌人·」前缀的短名（HUD 空间小，卡片上用它） */
  short: string;
  description: string;
  /** 这一类占几个回合（本季 3） */
  slots: number;
  /**
   * 客户端图标贴图名（`fly_icon` / `special_icon` …，来自 `enemyTypeDatas[].icon`）。
   *
   * 是**数据里的名字**、不是路径：真图由 `scripts/gen_autochess_ui_icons.py` 按名入库，
   * 前端用 `HudIcon` 去台账里查。致命 / 复苏这两类的源图没解出来（热更包没合并），
   * 查不到就只写文字 —— 所以这里是空串而不是 null，省得模板里再分一层。
   */
  icon: string;
}

/**
 * HUD 的候选类型 = `enemyTypeDatas` 里 `involveRandom` 的那些，按 `sortId` 排。
 *
 * **不能用 `count > 0` 当判据**：`SPECIAL`（特异）的 `count` 是 -1，但它 `involveRandom = false`，
 * 本来就不进随机池；反过来若哪天某个类型 `count = -1` 却参与随机，那就该显示「不限回合数」。
 */
export function enemyTypeOptions(file: AutochessEnemiesFile | null | undefined): EnemyTypeOption[] {
  if (!file) return [];
  const randomDict = file.specialEnemyRandomTypeDict ?? {};
  return Object.values(file.enemyTypeDatas ?? {})
    .filter((t) => t.involveRandom)
    // `sortId` 有并列（折射 / 致命 / 复苏 都是 7），再用游戏自己的 `typeIdentifier` 定序
    .sort((a, b) => a.sortId - b.sortId || a.typeIdentifier - b.typeIdentifier || a.type.localeCompare(b.type))
    .map((t) => {
      const slots = randomDict[t.type]?.count ?? 0;
      return {
        type: t.type,
        name: t.name,
        short: t.name.replace(/^特训敌人·/, ""),
        description: t.description,
        // count ≤ 0 表示「数据没给回合数」（本季不该出现）：按 1 处理，避免除零式的静默失效
        slots: slots > 0 ? slots : 1,
        icon: t.icon ?? "",
      };
    });
}

/**
 * 固定的「特异」计数器（第 4 个，不可取消）。
 *
 * 数据里 `SPECIAL` 的 `count` 是 -1（＝不进随机池），回合数按 `SPECIAL_SLOTS` 给。
 * 拿不到 `enemyTypeDatas.SPECIAL`（数据缺项）时返回 `null`，看板就只画 3 类 —— 不编造名字。
 */
export function specialOption(
  file: AutochessEnemiesFile | null | undefined,
): EnemyTypeOption | null {
  const t = file?.enemyTypeDatas?.[SPECIAL_ENEMY_TYPE];
  if (!t) return null;
  return {
    type: t.type,
    name: t.name,
    short: t.name.replace(/^特训敌人·/, ""),
    description: t.description,
    slots: SPECIAL_SLOTS,
    icon: t.icon ?? "",
  };
}

/** 看板上的计数器：特异（固定）+ 本局抽中的 3 类；顺序固定，渲染不会跳。 */
export function counterTypes(
  run: HudRun,
  options: readonly EnemyTypeOption[],
  special: EnemyTypeOption | null,
): EnemyTypeOption[] {
  return [...(special ? [special] : []), ...options.filter((o) => run.enemyTypes.includes(o.type))];
}


/** 上一回合 / 下一回合（夹在 1–15）。 */
export function shiftRound(run: HudRun, delta: number): HudRun {
  return { ...run, round: clampRound(run.round + delta) };
}

/** 盟约分组的两只壳（核心 / 附加）—— `usableBonds` 与 `bannedBonds` 共用，两半的分组不会分叉 */
function bondGroupShell(shown: readonly Bond[]): { key: "core" | "additional"; title: string; items: Bond[] }[] {
  return [
    { key: "core", title: "主要盟约", items: shown.filter((b) => bondGroupOf(b) === "core") },
    { key: "additional", title: "附加盟约", items: shown.filter((b) => bondGroupOf(b) !== "core") },
  ];
}

/**
 * HUD 上要显示的盟约：**只显示可用的**，分「主要（核心）」与「附加」两组。
 *
 * 附加组 = **所有非核心盟约**，包含特殊盟约（投资人 / 调和 / 协防干员 / 独行 / 绝技）——
 * 这与游戏「确认本局信息」那一页的分组一致：页面上 16 个非核心盟约都排在「附加盟约」标题下
 * （国服实机截图 10 + 6）。2026-11-22 用户实机反馈「副盟约识别不全」的根因就是这里：
 * 识别读到了 26 个，但 HUD 按旧口径把 5 个特殊盟约过滤掉了，看起来少了 5 个。
 *
 * 组内顺序沿用数据顺序（= `identifier` 顺序，国服页面也是这个顺序）。
 */
export function usableBonds(
  bonds: readonly Bond[],
  banned: readonly string[],
): { key: "core" | "additional"; title: string; items: Bond[] }[] {
  const bannedSet = new Set(banned);
  return bondGroupShell(bonds.filter((b) => !bannedSet.has(b.bondId)));
}

/**
 * 本局**被禁的**盟约，分组与 `usableBonds` 完全同一口径（主要 / 附加，组内数据顺序）。
 *
 * 2026-12-11 用户：「实况窗的盟约卡，标题栏添加一个『可用/禁用』切换按钮」——「禁用」那一半
 * 就是它。两半互补：可用 + 禁用 = 整本盟约表（ADR-0168）。
 */
export function bannedBonds(
  bonds: readonly Bond[],
  banned: readonly string[],
): { key: "core" | "additional"; title: string; items: Bond[] }[] {
  const bannedSet = new Set(banned);
  return bondGroupShell(bonds.filter((b) => bannedSet.has(b.bondId)));
}


/** 本局抽中的 3 类（按候选顺序，保证渲染稳定）。 */
export function pickedOptions(run: HudRun, options: readonly EnemyTypeOption[]): EnemyTypeOption[] {
  return options.filter((o) => run.enemyTypes.includes(o.type));
}

// ---- 「特训敌人」面板（HUD 展开区；口径 = 地图页波次信息**下面**那张面板）----
//
// 一张面板 = 一类特训敌人；一行 = `specialEnemyInfoDict` 的一条随机组：
//   本体（`specialEnemyKey`）→ 它带的普通（`attachedNormalEnemyKeys`）→ 它带的精英（`attachedEliteEnemyKeys`）。
// ⚠️ 这里**不去重**：地图页画的就是这张表的原始行数（同类下 10~17 条），
//    同一个普通兵在多条里重复出现是事实 —— 每条随机组的搭配不同，去重后搭配就丢了。

/** 面板一行里的一个头像：本体是「特训」，随行的是「普通 / 精英」（决定 `×N` 用哪类槽位预算）。 */
export interface RosterCell {
  id: string;
  kind: SlotKind;
}

/** 面板一行 = 一条随机组。 */
export interface RosterRow {
  /** 本体 `specialEnemyKey`（也是这一行的 key） */
  key: string;
  /** `randomWeight`：同一半场内抽到它的权重 */
  weight: number;
  /** `isInFirstHalf`：上半场（前半回合）才出 */
  isFirstHalf: boolean;
  /** 图鉴 index（排序用，也是头像左上角那个角标） */
  index: string;
  /** [本体(特训), 附带普通…, 附带精英…] */
  cells: RosterCell[];
}

/** 一类特训敌人的「特训敌人」面板。 */
export interface EnemyRoster {
  type: string;
  /** 全名（数据里带「特训敌人·」前缀，面板标题原样用） */
  name: string;
  description: string;
  involveRandom: boolean;
  rows: RosterRow[];
}

/**
 * 取某类特训敌人的面板（地图页 `possibleEnemyGroups` 的同源口径）。
 *
 * @param indexOf 敌人 → 图鉴 index（排序用；HUD 从 `enemies.json` 取，缺席就排不出稳定顺序）
 * @returns 数据里没有这一类时 null（不编一个空面板）
 */
export function rosterOf(
  file: AutochessEnemiesFile | null | undefined,
  type: string,
  indexOf: (enemyId: string) => string = () => "",
): EnemyRoster | null {
  const meta = Object.values(file?.enemyTypeDatas ?? {}).find((t) => t.type === type);
  if (!meta) return null;
  const rows = Object.values(file?.specialEnemyInfoDict ?? {})
    .filter((s) => s.type === meta.type)
    .map<RosterRow>((s) => ({
      key: s.specialEnemyKey,
      weight: s.randomWeight ?? 0,
      isFirstHalf: !!s.isInFirstHalf,
      index: indexOf(s.specialEnemyKey),
      cells: [
        { id: s.specialEnemyKey, kind: "特训" as SlotKind },
        ...(s.attachedNormalEnemyKeys ?? []).map((id) => ({ id, kind: "普通" as SlotKind })),
        ...(s.attachedEliteEnemyKeys ?? []).map((id) => ({ id, kind: "精英" as SlotKind })),
      ].filter((c) => !!c.id),
    }))
    // 上半在前，同半场内按图鉴 index（与地图页 `compareEnemyIndex` 同一个比较器）
    .sort((a, b) =>
      a.isFirstHalf === b.isFirstHalf
        ? compareEnemyIndex(a.index, b.index)
        : a.isFirstHalf
          ? -1
          : 1,
    );
  return {
    type: meta.type,
    name: meta.name ?? meta.type,
    description: meta.description ?? "",
    involveRandom: !!meta.involveRandom,
    rows,
  };
}

// ---- 本局首领的候选项：**普通 / 隐秘核心**要分开（用户 2026-11-21：「普通boss和隐藏boss区分一下」）----
//
// 数据里同一只首领有两套（`bossInfoDict[*].isHidingBoss`）：
//   普通版 `boss_1`…`boss_4` / `boss_6` / `boss_7` / `boss_11`…`boss_13` / `boss_17`（10 只）
//   隐藏版 `boss_8/9/10`、`boss_14/15/16`（6 只，敌人 id 带 `_2` 后缀）
// 两套的**图鉴名字一模一样**（都是「假想敌：胄」这种），不标出来在下拉里根本选不出哪个是哪个 ——
// 而它们换的是不同的关卡（隐藏版只出现在回合 15 的 `h08_*`），选错就等于整局的图都拿错。
//
// 「隐秘核心」是游戏自己的叫法（「终极（隐秘核心）」那一档），面板的「敌人」页早就这么分了
// （`EnemyTab.vue` 的「隐秘核心 · 最终领袖」组 + 名字后缀），HUD 沿用同一个词。

/** 隐藏首领在界面上的叫法（与面板「敌人」页同一套）。 */
export const HIDDEN_BOSS_LABEL = "隐秘核心";

/** 这个 bossId 是不是隐藏（隐秘核心）首领；没选 / 数据里没有 → false。 */
export function isHiddenBoss(
  file: AutochessEnemiesFile | null | undefined,
  bossId: string | null | undefined,
): boolean {
  if (!bossId) return false;
  return !!file?.bossInfoDict?.[bossId]?.isHidingBoss;
}

// ---- 入场路线：**只画飞行**，且**一条一条分开**（用户 2026-11-21）----
//
// 用户：「只有飞行敌人要路线图，其他敌人不需要。」「路线改成点了那个敌人就显示该敌人的所有路线，
// 每个路线分开，并且可以切换显示/隐藏。」
//
// 两条判据都在这里（组件只负责画）：
//   ① 要不要画 → `needsRouteMap`（只有 FLY）；
//   ② 画哪几条 → `routeIndicesOfSlot`（被点那颗头像的「机动·形态」对应的模板槽位用到的路线号）。

/**
 * 这个敌人要不要画入场路线：**只有飞行**。
 *
 * 为什么地面不给：地面敌人沿地形走到门，棋盘本身就把门在哪儿写着了（没标定时 HUD 的网格画法连
 * 「出 / 守」都标出来了），叠一条线是纯噪音；而一条随机组里有 5 个槽位形态，全画会把 910×512 的
 * 实机图糊满，飞行的走廊反而看不见了 —— 而飞行的路线是**直线穿场**的，玩家真正需要记的就是它。
 * 机动未知（数据里查不到）也按「不画」处理：宁可少一条线，不要瞎猜一条。
 */
export function needsRouteMap(motion: WaveMotion | null | undefined): boolean {
  return motion === "FLY";
}

/** 槽位含义：`FLY` + `普通` → `飞行·普通`（就是 `mapModel.TEMPLATE_SLOT_MEANING` 那套字符串）。 */
export function slotMeaningOf(motion: WaveMotion, kind: SlotKind): string {
  return `${motion === "FLY" ? "飞行" : "地面"}·${kind}`;
}

/**
 * 被点的那个敌人本回合会走哪几条路线（`routeIndex`，升序去重）。
 *
 * 为什么不是「一条固定路线」：真实敌人是**随机替换**模板槽位的（`mapModel.predictedRoundCount`
 * 里那套战力换算），同一个敌人这一局落在 `飞行·普通` 的哪一格上并不确定。所以「这个敌人的
 * 所有路线」= 本回合所有同「机动·形态」槽位用到的路线号 —— 它们都是它可能出现的地方。
 *
 * 复算见 `.dev/probe_routes.mjs`：回合 4 的 `飞行·普通` 有 3 个槽位，分别走路线 4 / 5 / 8。
 */
export function routeIndicesOfSlot(
  level: MapLevel | null | undefined,
  kind: SlotKind,
  motion: WaveMotion,
): number[] {
  if (!level) return [];
  const want = slotMeaningOf(motion, kind);
  const seen = new Set<number>();
  for (const s of level.spawns ?? []) {
    if (HIDDEN_SPAWN_ENEMY_KEYS.has(s.enemy)) continue;
    if (TEMPLATE_SLOT_MEANING[s.enemy] !== want) continue;
    if (!(s.routeIndex >= 0)) continue;
    seen.add(s.routeIndex);
  }
  return [...seen].sort((a, b) => a - b);
}

// ---- 实机战场图（`docs/adr/0037` §6c）----
//
// 每张战场（`#01`~`#12` = 地形 `m01`~`m12`）有 **3 个场地**，PRTS 那页的标题就是用途：
//   场地 1 常规场地     → 回合 1–13
//   场地 2 联防场地     → **联机玩法专用，本工具暂不用**（用户 2026-11-21 的口径）
//   场地 3 最终领袖场地 → 回合 14 与 15（两个首领关共用同一张场地）
// 本局用哪张战场是**开局确定**的（同首领 / 禁用盟约），所以它也是 `HudRun` 的字段。

/**
 * 回合 → 场地序号（1 或 3）。
 *
 * ⚠️ 这条映射来自用户口径（2026-11-21：「回合 14、15 都是最终领袖场地，联防场地是联机玩法特有的，
 * 暂时不需要」），不是客户端数据；实机如果对不上，只改这里 +
 * `scripts/gen_autochess_stage_images.py` 的 `FIELD_ROUNDS`。
 */
export function fieldIndexOfRound(round: number): 1 | 3 {
  return round > HUD_LAST_ROUND ? 3 : 1;
}

/** 本局战场（按 `#NN` 取清单条目；没选 / 清单里没有 → null）。 */
export function battlefieldOf(
  file: AutochessStageImagesFile | null | undefined,
  no: string | null | undefined,
): AutochessStageImagesFile["battlefields"][number] | null {
  if (!no) return null;
  return (file?.battlefields ?? []).find((b) => b.no === no) ?? null;
}

/** 标定用的键：**每张场地各标一次**（同一战场的三个场地透视不同）。 */
export function stageCalibrationKey(terrainId: string, fieldIndex: number): string {
  return `${terrainId}-${fieldIndex}`;
}

/**
 * 本工具**当前只画常规场地**（回合 1–13）。
 *
 * 最终领袖场地（回合 14–15）的 PRTS 实机图只框到半张棋盘（另一半出框 / 被遮挡），四个角根本标不出来；
 * 硬标一组只会把路线画到不该去的地方。用户 2026-11-21：「boss图只有一半无法标定，以后再说。
 * boss回合先用网格地图替代」。所以 `stageFieldOfRound` 对 14/15 返回 null，详情卡退回**网格画法**
 * （和没选战场时同一条路径，6×17 的棋盘照样画得出来）。
 *
 * 以后拿到能标的图（或解包的整图）时，把这个常量改成 `[1, 3]` / 去掉这层过滤即可 ——
 * `fieldIndexOfRound` 的回合映射一直在，没被删。
 */
export const STAGE_DRAWABLE_FIELD_INDEX = 1;

/** 本局第 `round` 回合该画哪张实机底图（没选战场 / 清单缺项 / 该场地还画不了 → null）。 */
export function stageFieldOfRound(
  file: AutochessStageImagesFile | null | undefined,
  no: string | null | undefined,
  round: number,
): {
  key: string;
  url: string;
  kind: string;
  fieldIndex: number;
} | null {
  const bf = battlefieldOf(file, no);
  if (!bf) return null;
  const idx = fieldIndexOfRound(round);
  // 最终领袖场地暂时不画（见 `STAGE_DRAWABLE_FIELD_INDEX` 的注释）：boss 回合退回网格
  if (idx !== STAGE_DRAWABLE_FIELD_INDEX) return null;
  const f = bf.fields.find((x) => x.index === idx);
  if (!f) return null;
  return {
    key: stageCalibrationKey(bf.terrainId, idx),
    url: `/stage-act3/${f.file}`,
    kind: f.kind,
    fieldIndex: idx,
  };
}

