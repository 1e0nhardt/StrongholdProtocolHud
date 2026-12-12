// 地图数据模型：把 raw LevelsFile 规范化为地图页可直接渲染的结构。
// 纯 TypeScript，无副作用，便于测试与后续在 extract 脚本里复用同一种归一化逻辑。

import type {
  BattleData,
  LevelSummary,
  LevelsFile,
  RawCheckpoint,
  Route,
  RoutePoint,
} from "./dataTypes";
import { bfsGridPath } from "./gridPath";

// 邻居尝试顺序（上→左→下→右）与 BFS 本体都在共用内核里；这里转出去，地图页的调用方
// （`MapTab.vue`、`verify_map_routes.mjs`）与口径文档都还按 `mapModel.WALK_DIR_ORDER` 引用。
export { WALK_DIR_ORDER } from "./gridPath";

export interface NormalizedRoute {
  motionMode: "WALK" | "FLY" | "E_NUM";
  start: RoutePoint;
  end: RoutePoint;
  /** 有坐标的检查点（展示坐标，按原始顺序）——给「点一下看路线」这类用途。 */
  checkpoints: RoutePoint[];
  /** 全部检查点动作（含等待/消失/传送落地），渲染按它拆段。 */
  steps: RouteStep[];
}

export interface LevelAppearance {
  mode: string;
  modeLabel: string;
  rounds: number[];
  bossIds: string[];
}

export interface MapLevel {
  levelId: string;
  folder: string;
  label: string;
  role: string;
  mapRows: number;
  mapCols: number;
  map: number[][];
  tiles: LevelSummary["tiles"];
  routes: NormalizedRoute[];
  extraRoutes: NormalizedRoute[];
  spawns: LevelSummary["spawns"];
  terrainId: number;
  terrainLabel: string;
  specialTerrains: string[];
  appearances: LevelAppearance[];
  isDataTemplate: boolean;
}

export interface TerrainGroup {
  terrainId: number;
  terrainLabel: string;
  specialTerrains: string[];
  levelIds: string[];
}

export interface ModeOption {
  mode: string;
  label: string;
}

export interface MapModel {
  levels: MapLevel[];
  terrains: TerrainGroup[];
  /** 战斗回合（通用战场的 23 份出怪/路线配置，应用在各地形棋盘上） */
  rounds: MapLevel[];
  modes: ModeOption[];
}

export const CELL = 24;

// ---- 地图裁剪 ----
// 只显示「游戏地图坐标（左下角原点，顺序 (col, row)，即横向·纵向）」的作战区域：
// 普通回合 = (0,7)~(10,13) 约 11×7；渲染时换算到 top-left 显示网格：
// displayRow = mapRows - 1 - row；col 不变。
export const MAP_CROP = { colStart: 0, colEnd: 10, rowStart: 7, rowEnd: 13 };

// Boss 阶段（回合 14/15，h07_*/h08_* 关卡）：战场区为整板底部 (0,0)~(20,6)，暂无实际地图截图。
export const BOSS_CROP = { colStart: 0, colEnd: 20, rowStart: 0, rowEnd: 6 };

/** 该关是否 Boss 阶段（最终首领 h07 / 隐藏首领 h08 关卡；普通 h01~h06 不命中）。 */
export function isBossStageLevel(levelId: string): boolean {
  return /_h0[78]_/.test(levelId);
}

/** 棋盘尺寸（`mapRows` × `mapCols`）。裁剪口只认尺寸，不认关卡 id。 */
export interface BoardSize {
  mapRows: number;
  mapCols: number;
}

/**
 * 只有旧赛季（act1 / act2）的 19×21 战场需要裁剪：
 * 那时整张图 19 行里只有中间 7 行是作战区（`MAP_CROP`），Boss 关取底部 7 行（`BOSS_CROP`）。
 *
 * 2026-11-06 常驻版（act3）把战场改成了 **5×9 / 6×17** 的小棋盘，整块都是作战区；
 * 地形棋盘（m0X）则变成 **36×55** 的大图，两者尺寸不同，不能再按 19×21 的坐标裁剪。
 * 所以「不是 19×21」一律返回整块棋盘 —— 裁剪是旧赛季的特例，不是通用规则。
 */
export function usesLegacyCrop(board: BoardSize): boolean {
  return board.mapRows === 19 && board.mapCols === 21;
}

export function gridCrop(board: BoardSize, boss = false): { rowStart: number; rowEnd: number; colStart: number; colEnd: number } {
  if (!usesLegacyCrop(board)) {
    return { rowStart: 0, rowEnd: board.mapRows - 1, colStart: 0, colEnd: board.mapCols - 1 };
  }
  const c = boss ? BOSS_CROP : MAP_CROP;
  return {
    rowStart: board.mapRows - 1 - c.rowEnd,
    rowEnd: board.mapRows - 1 - c.rowStart,
    colStart: c.colStart,
    colEnd: c.colEnd,
  };
}

export function cropViewBox(board: BoardSize, boss = false): string {
  const c = gridCrop(board, boss);
  const x = c.colStart * CELL;
  const y = c.rowStart * CELL;
  const w = (c.colEnd - c.colStart + 1) * CELL;
  const h = (c.rowEnd - c.rowStart + 1) * CELL;
  return `${x} ${y} ${w} ${h}`;
}

/** 判断显示网格坐标 (r, c) 是否落在裁剪区内（r、c 为 top-left 显示坐标）。 */
export function isInCrop(board: BoardSize, r: number, c: number, boss = false): boolean {
  const k = gridCrop(board, boss);
  return r >= k.rowStart && r <= k.rowEnd && c >= k.colStart && c <= k.colEnd;
}

// ---- tile 视觉与语义 ----

export const TILE_COLORS: Record<string, string> = {
  tile_road: "#5d6a7d", // 道路（可部署近战）
  tile_floor: "#3a4253", // 地面/整备位
  tile_start: "#c9553a", // 出怪点（红门）
  tile_end: "#3f7bd9", // 保护目标点（蓝门）
  tile_forbidden: "#191d26", // 仅飞行空域
  tile_telin: "#9a6bd6", // 传送入口
  tile_telout: "#4fb8a0", // 传输出口
  tile_achand: "#3d5a4a", // 整备区
  tile_fence_bound: "#6d6db8", // 围栏（靛蓝）
  tile_infection: "#e0523a", // 活性源石
  tile_deepsea: "#2e6bd6", // 深水区
  tile_mire: "#6f7a2e", // 沼泽
  tile_smog: "#8a7a4a", // 排气格栅
  tile_wall: "#dba13a", // 射击台（琥珀金）
};
export const TILE_DEFAULT = "#242936";

export const TILE_LABELS: Record<string, string> = {
  tile_road: "道路(可部署)",
  tile_floor: "地面",
  tile_start: "出怪点",
  tile_end: "保护目标",
  tile_forbidden: "仅飞行空域",
  tile_telin: "传送点入",
  tile_telout: "传送点出",
  tile_achand: "整备区",
  tile_fence_bound: "围栏",
  tile_infection: "活性源石",
  tile_deepsea: "深水区",
  tile_mire: "沼泽",
  tile_smog: "排气格栅",
  tile_wall: "射击台",
};

// 特殊地形（会在图例里单独标注）
export const SPECIAL_TERRAIN_KEYS = [
  "tile_infection",
  "tile_deepsea",
  "tile_mire",
  "tile_smog",
  "tile_wall",
] as const;

// 出怪槽位模板（autoChessData.constData.templateEnemy*）→ 真实含义。
// level 文件 wave 里的 SPAWN key 大多是这 8 个占位模板敌人，运行时由随机层替换。
export const TEMPLATE_SLOT_MEANING: Record<string, string> = {
  enemy_1422_lrsldr: "地面·普通",
  enemy_1427_lrnazg: "地面·精英",
  enemy_1425_lrcmra: "地面·特训",
  enemy_1005_yokai: "飞行·普通",
  enemy_1042_frostd: "飞行·精英",
  enemy_1040_bombd: "飞行·特训",
  enemy_1000_gopro_2: "地面·衍生物",
  enemy_1041_lazerd: "飞行·衍生物",
};

// 固定流程单位（不参与随机出怪），不在「敌人出怪」列表展示。
// 炎佑 = enemy_9012_acloon：炎国天师机关术实体，每回合 route 0 固定出现。
export const HIDDEN_SPAWN_ENEMY_KEYS: ReadonlySet<string> = new Set(["enemy_9012_acloon"]);

// ---- 波次信息的组成（Boss 回合与其他回合不同，见 REQ-MAP-055）----
// 回合 14/15 是首领关（`h07_*` / `h08_*`）。这些关卡的 wave 里除了 8 个模板槽位，还**写死**了
// 首领本体（`bossEnemyMap[bossId].enemyId`，如 `enemy_9013_acstmk` 假想敌：胄）与该首领的
// **特色单位**（真实敌人，如「重装防御组长」「帝国的甲胄」）。后两类都不属于随机层，
// 不该跟着「地面/飞行」切换消失，所以面板上单独成组、**始终显示**。

export type WaveMotion = "WALK" | "FLY";

/** 出怪条目在「波次信息」里的角色。 */
export type WaveRole = "boss" | "unit" | "slot";

/**
 * `boss` = 首领本体（与本关 `bossId` 指向的敌人同 id，含同盟的 `boss_battle_multi_player` 分支）；
 * `unit` = 首领特色单位（本关写死的真实敌人，不参与随机层替换）；
 * `slot` = 随机层的模板槽位（地面/飞行 × 普通/精英/特训/衍生物）。
 * 非首领关一律按 `slot` 处理 —— 普通回合里零星的真实敌人（如 `_01` 的源石虫）仍跟随机动切换。
 */
export function waveRoleOf(enemyId: string, bossEnemyId: string | null, isBossRound: boolean): WaveRole {
  if (!isBossRound) return "slot";
  if (bossEnemyId && enemyId === bossEnemyId) return "boss";
  return TEMPLATE_SLOT_MEANING[enemyId] ? "slot" : "unit";
}

/**
 * 模板槽位自身的机动：由槽位含义（地面/飞行 × …）决定，**不看它这一关走的哪条路线** ——
 * 首领关的 `boss_escaped_fly` / `right_hand_blink` 等分支里，飞行槽位挂的是 WALK 路线，
 * 按路线分会把「飞行·普通」列到地面组里。
 */
export function slotMotionOf(enemyId: string): WaveMotion | null {
  const meaning = TEMPLATE_SLOT_MEANING[enemyId];
  if (!meaning) return null;
  return meaning.startsWith("飞行") ? "FLY" : "WALK";
}

/** 「波次信息」是否显示这一条：特训槽位跟着所选机动切，首领与首领特色单位始终显示。 */
export function waveRowVisible(role: WaveRole, motion: WaveMotion, selected: WaveMotion): boolean {
  return role !== "slot" || motion === selected;
}

// ---- 悬赏怪的入场路线（机变「悬赏决策」/ 策略「神秘顾客」）----
//
// 悬赏载荷（`effectBuffInfoDataDict`）里只有 `enemy_id` / `count` / `coin` / `round`，**没有路线**；
// 路线是入场时现算的：客户端 `AutoChessLevelEnemyManager` 把追加的敌人挂到本关模板里
// **第一条同机动的普通槽位动作**上（飞行 = `enemy_1005_yokai`，地面 = `enemy_1422_lrsldr`），
// 继承它的 `routeIndex`（一条都找不到才退回第 0 条 wave 动作）。所以同一回合里所有飞行悬赏
// **共用一条**路线，与具体是哪只怪无关 —— 定案见 `docs/research/地图_出怪与模式解析.md` §3.6。
//
// 回合档位（本季、本模式 = 3/9/11 机变）：3 是悬赏档，9 是固定 boss 悬赏档，11 是混合档；
// 4 也要算 —— 3 回合选到的悬赏卡是「接下来两场作战」，第二场就在 4。
export const BOUNTY_ROUNDS: readonly number[] = [3, 4, 9, 11];

/**
 * 会出**飞行**悬赏怪的档：3 / 4 / 11。
 *
 * 9 那一档的 24 条 boss 悬赏（`enemyeffect_b_*`）按数据全是地面（`enemy_database` 的
 * `motion = WALK`），所以 9 回合不会出现飞行悬赏 —— 用户 2026-11-22 实机确认「R9 确实不会出飞行怪」。
 */
export const BOUNTY_FLY_ROUNDS: readonly number[] = [3, 4, 11];

/**
 * 悬赏档**会加几只怪**（用户 2026-11-25 定的口径）：
 *
 * > 「R3/4 都是加一只怪，R9 是加一个小 boss，R11 可能加一只也可能不加。」
 *
 * - 3 / 4：各 **+1**（3 回合选到的悬赏是「接下来两场作战」，第二场在 4，所以两档都加）；
 * - 9：**+1**，是一只**小 boss**（24 条 boss 悬赏全地面，`BOUNTY_FLY_ROUNDS` 里没有 9）；
 * - 11：**+0 或 +1**（混合档，可能不来 —— 显示时要写成区间，不许替玩家拍板）；
 * - 其它回合：0。
 *
 * 这是**玩法事实**，不是从数据里读出来的（悬赏卡只在机变里由玩家选，客户端不告诉 HUD 选没选）。
 * 所以 `min` 是「确定会来」的只数、`max` 是「最多」的只数；`min !== max` 就是「可能」。
 */
export interface BountyExtra {
  /** 至少加几只（确定会来） */
  min: number;
  /** 最多加几只（可能来的那部分在 `max - min`） */
  max: number;
  /** 备注（例如 9 回合那只「小 boss」） */
  note?: string;
}

const BOUNTY_EXTRA: Record<number, BountyExtra> = {
  3: { min: 1, max: 1 },
  4: { min: 1, max: 1 },
  9: { min: 1, max: 1, note: "小 boss" },
  11: { min: 0, max: 1 },
};

/** 这一回合的悬赏怪只数（不在悬赏档就是 null）。 */
export function bountyExtraOfRound(round: number): BountyExtra | null {
  return BOUNTY_EXTRA[round] ?? null;
}

/** 本回合会不会有悬赏怪（可能是 0 只：悬赏要玩家在机变里自己选，可能根本没选）。 */
export function isBountyRound(round: number): boolean {
  return BOUNTY_ROUNDS.includes(round);
}

/** 本回合会不会出**飞行**悬赏怪（R9 那一档没有飞行目标）。 */
export function hasFlyingBounty(round: number): boolean {
  return BOUNTY_FLY_ROUNDS.includes(round);
}

/**
 * **机变（悬赏选择）发生在哪几回合**：本季终极档是 3 / 9 / 11。
 *
 * 与 `BOUNTY_ROUNDS` 的区别：那个是「会出悬赏怪」的回合（含 4 —— R3 选的卡是「接下来两场」），
 * 这个是**玩家能选卡**的回合。HUD 的时效判断要的是后者（用户 2026-11-29：过了选择回合就该收选项）。
 */
export const BOUNTY_SELECT_ROUNDS: readonly number[] = [3, 9, 11];

/**
 * 某一档悬赏的**最后一场**：从选择回合起、连续「有悬赏怪」的回合往后数。
 *
 * R3 → 4（「接下来两场」= R3 / R4）、R9 → 9、R11 → 11；`selRound` 不是机变回合 = null。
 * 表就是 `BOUNTY_EXTRA` 的回合键 —— 和「哪些回合会出悬赏怪」是同一条玩法事实，不另写一份。
 */
export function bountyLastRound(selRound: number): number | null {
  if (!BOUNTY_SELECT_ROUNDS.includes(selRound)) return null;
  let last = selRound;
  while (BOUNTY_EXTRA[last + 1]) last += 1;
  return last;
}

/**
 * 悬赏怪入场所走的那条路线号（`level.routes[]` 下标）。
 *
 * 口径 = 客户端 `AutoChessLevelEnemyManager._GetSpEnemyActionData`：先在本关 `wave` 里找
 * 同机动的**普通**槽位（飞行 `enemy_1005_yokai` / 地面 `enemy_1422_lrsldr`）的第一条 SPAWN 动作，
 * 找不到才退回第一条 wave 动作。`branch` 动作不参与（客户端拿的是 `originActionDatas`，即 wave 排期）。
 *
 * @returns 没有 wave 动作（或一条路线都没有）时 null
 */
export function bountyHostRoute(level: MapLevel | null | undefined, motion: WaveMotion): number | null {
  if (!level) return null;
  const want = motion === "FLY" ? "enemy_1005_yokai" : "enemy_1422_lrsldr";
  const wave = (level.spawns ?? []).filter((s) => (s.src ?? "wave") === "wave" && s.routeIndex >= 0);
  if (!wave.length) return null;
  const host = wave.find((s) => s.enemy === want) ?? wave[0];
  return host.routeIndex;
}

// ---- 战力 → 实际出怪数量（反编译定案，见 docs/research/出怪与商店_客户端机制定案.md §2/§3）----
// 关卡 JSON 里模板槽位的 `count` 是**战力预算**，不是只数；运行时按下面的换算改成真实只数。
// 这里只放纯函数，属性与常数由调用方从数据里取（`enemies.json` + `autochess_enemies.json`）。

/** 算战力用的四条属性（`enemies.json` 的 `levels[0]`，与定案 §2 的路径 B 一致）。 */
export interface EnemyAttrs {
  maxHp: number;
  atk: number;
  def: number;
  magicResistance: number;
}

/** 加权系数（`constEnemyFactors`）；缺数据时的出厂值就是定案 §2 读出来的那一组。 */
export interface PowerFactors {
  maxHp: number;
  atk: number;
  def: number;
  magicResistance: number;
}

export const DEFAULT_POWER_FACTORS: PowerFactors = { maxHp: 1, atk: 5, def: 3, magicResistance: 3 };
export const DEFAULT_REPLACED_COUNT_RANGE = { min: 1, max: 5 };

/** 战力 = maxHp×1 + atk×5 + def×3 + res×3（系数可覆盖）。属性缺失/非数返回 null。 */
export function enemyPower(attrs: EnemyAttrs | null | undefined, factors: PowerFactors = DEFAULT_POWER_FACTORS): number | null {
  if (!attrs) return null;
  const values = [attrs.maxHp, attrs.atk, attrs.def, attrs.magicResistance];
  if (!values.every((v) => Number.isFinite(v))) return null;
  return (
    attrs.maxHp * factors.maxHp + attrs.atk * factors.atk + attrs.def * factors.def + attrs.magicResistance * factors.magicResistance
  );
}

/** 有效战力 = 战力 ÷ `enemyBattleEffectivenessFactor`（factor 越小单只算得越强，不是折扣）。 */
export function enemyEffectivePower(
  attrs: EnemyAttrs | null | undefined,
  factor = 1,
  factors: PowerFactors = DEFAULT_POWER_FACTORS,
): number | null {
  const p = enemyPower(attrs, factors);
  if (p === null) return null;
  const f = Number.isFinite(factor) && factor > 0 ? factor : 1;
  return p / f;
}

/** C# `Math.Round` 的 half-to-even（银行家舍入）—— 公式里的取整就是它（定案 §3 由常量池确认）。 */
export function roundHalfEven(x: number): number {
  const floor = Math.floor(x);
  const frac = x - floor;
  if (frac > 0.5) return floor + 1;
  if (frac < 0.5) return floor;
  return floor % 2 === 0 ? floor : floor + 1;
}

/** 实际只数 = clamp(round(槽位战力预算 ÷ 真实敌人有效战力), min, max)。参数不可用时返回 null。 */
export function replacedEnemyCount(
  budget: number,
  realEffectivePower: number,
  range: { min: number; max: number } = DEFAULT_REPLACED_COUNT_RANGE,
): number | null {
  if (!Number.isFinite(budget) || !Number.isFinite(realEffectivePower) || realEffectivePower <= 0) return null;
  const n = roundHalfEven(budget / realEffectivePower);
  return Math.min(range.max, Math.max(range.min, n));
}

/** 特训敌人的「槽位种类」（与 `TEMPLATE_SLOT_MEANING` 里 `飞行·普通` 的后半段同一套）。 */
export type SlotKind = "普通" | "精英" | "特训";

/**
 * 某个真实敌人本回合的**预测只数**（按战力公式换算）。
 *
 * 口径（`docs/research/出怪与商店_客户端机制定案.md` §3）：回合 wave 里的模板槽位是随机层的替换
 * 对象；某成员只替换与自身机动（地面/飞行）相同的槽位，每个匹配槽位各自
 * `clamp(round(槽位战力预算 ÷ 该敌有效战力), min, max)`，再把各槽位的结果**求和**。
 * 没有匹配槽位 → 0（不是 null：0 的意思是「本回合这个机动没有这类槽位」）。
 *
 * 为什么放在内核：地图页与 HUD 都要算这个数，两处各写一遍必然漂移（HUD 上次就是这么漏的）。
 * `effOf` 由调用方给（模板与真实敌人各自的 `enemyEffectivePower`），内核不碰数据加载。
 */
export function predictedRoundCount(
  level: Pick<MapLevel, "spawns"> | null | undefined,
  kind: SlotKind,
  motion: WaveMotion,
  eff: number | null,
  range: { min: number; max: number } = DEFAULT_REPLACED_COUNT_RANGE,
  effOf: (enemyId: string) => number | null = () => null,
): number | null {
  if (!level || eff === null) return null;
  const meaning = `${motion === "FLY" ? "飞行" : "地面"}·${kind}`;
  let total = 0;
  for (const s of level.spawns) {
    if (s.src && s.src !== "wave") continue; // boss 分支（召唤/逃跑）是条件追加，不算战前排期
    if (TEMPLATE_SLOT_MEANING[s.enemy] !== meaning) continue;
    const templEff = effOf(s.enemy);
    if (templEff === null) continue;
    const n = replacedEnemyCount(templEff * (s.count ?? 0), eff, range);
    if (n !== null) total += n;
  }
  return total;
}

/** 判断某个 level 是否为「地形棋盘」（m0X 特殊地形展示图），否则视为「战斗回合」。 */
export function isTerrainBoard(levelId: string): boolean {
  return /m\d{2}$/.test(levelId);
}

// 实际战场截图 + 简称：地形（盟约 MXX / 下半 MXX）→ 图片文件名 / 简称。
// 图片放 assets/stages/，运行时由 public/stages/ 提供（见 README 与 assets/stages/README.md）。
export const STAGE_IMAGE_MAP: Record<string, string> = {
  "盟约 M01": "卫戍协议盟约_战场01_地图.png",
  "盟约 M02": "卫戍协议盟约_战场02_ver2_地图.png",
  "盟约 M03": "卫戍协议盟约_战场03_地图.png",
  "盟约 M04": "卫戍协议盟约_战场04_地图.png",
  "盟约 M05": "卫戍协议盟约_战场05_地图.png",
  "盟约 M06": "卫戍协议盟约_战场06_地图.png",
  "盟约 M07": "卫戍协议盟约_战场07_地图.png",
  "下半 M01": "卫戍协议盟约_战场05_ver2_地图.png",
  "下半 M02": "卫戍协议盟约_战场06_ver2_地图.png",
  "下半 M03": "卫戍协议盟约_战场07_ver2_地图.png",
  "下半 M04": "卫戍协议盟约_战场08_地图.png",
};

// 地形简称（用于地图页地形下拉框的选项文本）
export const STAGE_ALIAS_MAP: Record<string, string> = {
  "盟约 M01": "新手图",
  "盟约 M02": "白板图",
  "盟约 M03": "圣葬快乐图",
  "盟约 M04": "源石地板图",
  "盟约 M05": "纯水图",
  "盟约 M06": "风沙图",
  "盟约 M07": "树图",
  "下半 M01": "排风口图",
  "下半 M02": "沼泽图",
  "下半 M03": "排气栅格图",
  "下半 M04": "水图",
};

/** 由 folder + levelId 得到地形 key（"盟约 MXX" / "下半 MXX"）。 */
function stageKeyOf(folder: string, levelId: string): string | null {
  const season = folder === "act2autochess" ? "下半" : "盟约";
  const m = levelId.match(/m(\d{2})$/);
  return m ? `${season} M${m[1]}` : null;
}

/** 由地形棋盘 level 得到实际战场截图 URL（无对应图为 null）。 */
export function stageImageOf(level: Pick<MapLevel, "folder" | "levelId">): string | null {
  // 截图只有 act1 / act2 那套 19×21 的旧战场。act3 的 m0X 是 36×55 的大图，
  // 既没有对应截图，也不能和 5×9 / 6×17 的回合路线叠加 —— 直接不给图，界面走网格。
  if (level.folder !== "act1autochess" && level.folder !== "act2autochess") return null;
  const key = stageKeyOf(level.folder, level.levelId);
  if (!key) return null;
  const name = STAGE_IMAGE_MAP[key];
  return name ? `/stages/${name}` : null;
}

/** 关卡 → 地形 key（`盟约 M04` / `下半 M02`…），与 `STAGE_IMAGE_MAP` / `STAGE_ALIAS_MAP` 同一套键。
 *  手维护的障碍表（`map_obstacles.json`）也用它当键。 */
export function stageKeyOfLevel(level: Pick<MapLevel, "folder" | "levelId">): string | null {
  return stageKeyOf(level.folder, level.levelId);
}

/**
 * 模式 id → 显示名。名字取活动表 `modeDataDict[].name`（本季 `act3autochess` V3_1 / V3_1_1）：
 * 同盟 4 档 = 标准 / 险境 / 绝境 / 终极模拟；单人 = 极速模拟 + 规程等级 1–20；
 * 入门协议是教学的 `mode_training_2`。⚠️ 上一季的 `mode_single_normal/hard/abyss` 本季已不存在
 * （单人改成 20 档 `mode_single_1`~`_20`），旧映射（同盟·绝境 = `mode_multi_abyss`）是**错的**：
 * 本季 `mode_multi_abyss` 是**终极模拟**，`mode_multi_hard` 才是绝境。
 */
export const MODE_LABELS: Record<string, string> = {
  mode_training_2: "入门协议",
  mode_single_funny: "极速模拟",
  mode_multi_funny: "标准模拟",
  mode_multi_normal: "险境模拟",
  mode_multi_hard: "绝境模拟",
  mode_multi_abyss: "终极模拟",
  ...Object.fromEntries(
    Array.from({ length: 20 }, (_, i) => [`mode_single_${i + 1}`, `规程等级${i + 1}`]),
  ),
};

/** 模式显示名（查不到就退回 id；兼容上一季的 id） */
export function modeLabelOf(modeId: string): string {
  const legacy: Record<string, string> = {
    mode_single_normal: "单人·标准",
    mode_single_hard: "单人·险境",
    mode_single_abyss: "单人·绝境",
    mode_training_1: "入门协议",
  };
  return MODE_LABELS[modeId] ?? legacy[modeId] ?? modeId;
}

export function tileColor(level: Pick<MapLevel, "tiles">, cellIdx: number): string {
  const t = level.tiles[cellIdx];
  return t ? (TILE_COLORS[t.tileKey] ?? TILE_DEFAULT) : TILE_DEFAULT;
}

// ---- checkpoint 归一化 ----
// checkpoint 的 `type` 是**行为**，不是位置（上游字段；见 docs/research/地图_出怪与模式解析.md §3.5）：
//   MOVE             走到该格
//   PATROL_MOVE      往返巡逻
//   WAIT_FOR_SECONDS 原地等 `time` 秒
//   DISAPPEAR        消失（传送走）
//   APPEAR_AT_POS    传送落地 —— 成为新的起点，之后的点从它开始走
// 只留坐标会把「传送 + 等待」画成走路，而且 DISAPPEAR / WAIT 的坐标常用 (0,0) 占位（没有坐标），
// 于是一串假点把线拽向地图左下角（2026-10-02 首领关路线乱窜的根因）。

export type RouteStepType = "MOVE" | "PATROL_MOVE" | "WAIT_FOR_SECONDS" | "DISAPPEAR" | "APPEAR_AT_POS" | "UNKNOWN";

export interface RouteStep {
  type: RouteStepType;
  /** `WAIT_FOR_SECONDS` 的秒数；其它类型为 null。 */
  time: number | null;
  /** 展示坐标（已翻成 top-down）；「没有坐标」为 null（缺 position，或 DISAPPEAR/WAIT 的 (0,0) 占位）。 */
  point: RoutePoint | null;
}

const STEP_TYPES: readonly string[] = ["MOVE", "PATROL_MOVE", "WAIT_FOR_SECONDS", "DISAPPEAR", "APPEAR_AT_POS"];

export function stepTypeOf(raw: unknown): RouteStepType {
  return typeof raw === "string" && STEP_TYPES.includes(raw) ? (raw as RouteStepType) : "UNKNOWN";
}

export function normalizeCheckpoint(cp: RoutePoint | RawCheckpoint | null | undefined): RoutePoint | null {
  if (!cp) return null;
  const p = (cp as RawCheckpoint).position ?? (cp as RoutePoint);
  if (typeof p.row !== "number" || typeof p.col !== "number") return null;
  return { row: p.row, col: p.col };
}

/** 原始 checkpoint → 步骤：保留 type/time，坐标翻成展示坐标；「没有坐标」的两种情况都记成 null。 */
export function normalizeStep(
  cp: RoutePoint | RawCheckpoint | null | undefined,
  mapRows: number,
  mapCols = Number.POSITIVE_INFINITY,
): RouteStep | null {
  if (!cp) return null;
  const raw = cp as RawCheckpoint;
  const type = stepTypeOf(raw.type);
  const time = typeof raw.time === "number" ? raw.time : null;
  const p = normalizeCheckpoint(cp);
  // 两种「没有坐标」：① 出界的坐标（实测只有 h02 的 WAIT_FOR_SECONDS(-2,7) 一处）；
  // ② DISAPPEAR / WAIT_FOR_SECONDS 的 (0,0) 占位（MOVE / PATROL_MOVE / APPEAR_AT_POS 的坐标一定是真的）。
  const inGrid = p !== null && p.row >= 0 && p.row < mapRows && p.col >= 0 && p.col < mapCols;
  const placeholder = p !== null && p.row === 0 && p.col === 0 && (type === "DISAPPEAR" || type === "WAIT_FOR_SECONDS");
  return {
    type,
    time,
    point: inGrid && !placeholder ? { row: mapRows - 1 - p.row, col: p.col } : null,
  };
}

export function normalizeRoute(r: Route, mapRows: number, mapCols = Number.POSITIVE_INFINITY): NormalizedRoute {
  // 路线坐标原点在左下角（row 0 = 最底行），而 map 数组按 top-down 存储（row 0 = 最顶行）。
  // 这里把路线 row 翻转到与 map 数组一致：gridRow = mapRows - 1 - row；col 不变（同为左起 0）。
  const flip = (p: RoutePoint): RoutePoint => ({ row: mapRows - 1 - p.row, col: p.col });
  const steps = (r.checkpoints ?? [])
    .map((cp) => normalizeStep(cp, mapRows, mapCols))
    .filter((s): s is RouteStep => s !== null);
  const checkpoints = steps.map((s) => s.point).filter((p): p is RoutePoint => p !== null);
  const mm = r.motionMode === "FLY" ? "FLY" : r.motionMode === "WALK" ? "WALK" : "E_NUM";
  return {
    motionMode: mm,
    start: flip({ row: r.start.row, col: r.start.col }),
    end: flip({ row: r.end.row, col: r.end.col }),
    checkpoints,
    steps,
  };
}

// ---- 地形去重 ----

function terrainSignature(l: LevelSummary): string {
  const cells = l.map.map((row) => row.join(",")).join(";");
  const tiles = l.tiles
    .map((t) => `${t.tileKey}:${t.heightType}:${t.buildableType}:${t.passableMask}`)
    .join("|");
  return `${cells}#${tiles}`;
}

function specialTerrainsOf(l: LevelSummary): string[] {
  const present = new Set<string>();
  for (const t of l.tiles) {
    if ((SPECIAL_TERRAIN_KEYS as readonly string[]).includes(t.tileKey)) present.add(t.tileKey);
  }
  return [...present].sort();
}

function terrainLabelOf(folder: string, levelId: string, special: string[]): string {
  const key = stageKeyOf(folder, levelId);
  if (key) {
    const alias = STAGE_ALIAS_MAP[key];
    const names = alias || special.map((k) => TILE_LABELS[k]).join("、");
    return `${key}${names ? ` · ${names}` : ""}`;
  }
  return "通用战场";
}

// ---- battleData 反向索引 ----

function normalizeLevelRef(ref: string): string {
  // "Activities/ACT1AUTOCHESS/level_act1autochess_h07_01_S" -> "level_act1autochess_h07_01_s"
  const base = ref.split("/").pop() ?? ref;
  return base.toLowerCase();
}

function buildAppearances(battleData: BattleData | undefined, levelIdSet: Set<string>): Map<string, LevelAppearance[]> {
  const acc = new Map<string, LevelAppearance[]>();
  if (!battleData) return acc;
  for (const [mode, rounds] of Object.entries(battleData)) {
    const modeLabel = modeLabelOf(mode);
    for (const [roundStr, refs] of Object.entries(rounds)) {
      const round = Number(roundStr);
      for (const ref of refs) {
        const lid = normalizeLevelRef(ref.levelId);
        if (!levelIdSet.has(lid)) continue;
        let list = acc.get(lid);
        if (!list) {
          list = [];
          acc.set(lid, list);
        }
        let app = list.find((a) => a.mode === mode);
        if (!app) {
          app = { mode, modeLabel, rounds: [], bossIds: [] };
          list.push(app);
        }
        if (!app.rounds.includes(round)) app.rounds.push(round);
        if (ref.bossId && !app.bossIds.includes(ref.bossId)) app.bossIds.push(ref.bossId);
      }
    }
  }
  for (const list of acc.values()) {
    list.sort((a, b) => a.mode.localeCompare(b.mode));
    list.forEach((a) => a.rounds.sort((x, y) => x - y));
  }
  return acc;
}

function roleOf(levelId: string): string {
  if (levelId === "level_autochess_enemy_data") return "数据模板";
  if (/^level_act\dautochess_tr/.test(levelId)) return "教学";
  if (/escaped/.test(levelId)) return "逃脱";
  if (/h08/.test(levelId)) return "隐藏首领";
  if (/h07/.test(levelId)) return "最终首领";
  if (/^level_act\dautochess_h\d/.test(levelId)) return "高难回合";
  if (/^level_act\dautochess_m\d/.test(levelId)) return "特殊地形";
  return "普通回合";
}

// ---- 暂不展示的关卡 / 模式 ----
// 教学(tr)、逃脱(escaped)、数据模板(enemy_data)、单人首领(_s) 暂时不需要；
// 相应地在模式下拉里也去掉 入门协议(mode_training_1) 与单人(mode_single_*) 模式。
function isHiddenLevel(levelId: string): boolean {
  if (levelId === "level_autochess_enemy_data") return true; // 数据模板
  if (/^level_act\dautochess_tr/.test(levelId)) return true; // 教学
  if (/escaped/.test(levelId)) return true; // 逃脱
  if (/_s$/.test(levelId)) return true; // 单人首领（h07_XX_s / h08_XX_s）
  return false;
}

function isHiddenMode(mode: string): boolean {
  return mode === "mode_training_1" || mode.startsWith("mode_single_");
}

export function buildMapModel(file: LevelsFile): MapModel {
  const levels = (file.levels ?? []).filter((l) => !isHiddenLevel(l.levelId));
  const levelIdSet = new Set(levels.map((l) => l.levelId));
  const appearances = buildAppearances(file.battleData, levelIdSet);

  // 地形棋盘（m0X）去重
  const terrainLevels = levels.filter((l) => isTerrainBoard(l.levelId));
  const sigToTerrainId = new Map<string, number>();
  const terrainIdToGroup = new Map<number, TerrainGroup>();
  for (const l of terrainLevels) {
    const sig = terrainSignature(l);
    let tid = sigToTerrainId.get(sig);
    if (tid === undefined) {
      tid = sigToTerrainId.size;
      sigToTerrainId.set(sig, tid);
      terrainIdToGroup.set(tid, { terrainId: tid, terrainLabel: "", specialTerrains: specialTerrainsOf(l), levelIds: [] });
    }
    terrainIdToGroup.get(tid)!.levelIds.push(l.levelId);
  }
  for (const g of terrainIdToGroup.values()) {
    const sample = levels.find((l) => l.levelId === g.levelIds[0])!;
    g.terrainLabel = terrainLabelOf(sample.folder, sample.levelId, g.specialTerrains);
  }

  // LevelSummary → MapLevel（地形棋盘才有 terrainId；战斗回合为 -1）
  const toMapLevel = (l: LevelSummary): MapLevel => {
    const tid = sigToTerrainId.get(terrainSignature(l)) ?? -1;
    const g = tid >= 0 ? terrainIdToGroup.get(tid)! : null;
    return {
      levelId: l.levelId,
      folder: l.folder,
      label: levelLabel(l),
      role: roleOf(l.levelId),
      mapRows: l.mapRows,
      mapCols: l.mapCols,
      map: l.map,
      tiles: l.tiles,
      routes: l.routes.map((r) => normalizeRoute(r, l.mapRows, l.mapCols)),
      extraRoutes: l.extraRoutes.map((r) => normalizeRoute(r, l.mapRows, l.mapCols)),
      spawns: l.spawns,
      terrainId: tid,
      terrainLabel: g?.terrainLabel ?? "",
      specialTerrains: specialTerrainsOf(l),
      appearances: appearances.get(l.levelId) ?? [],
      isDataTemplate: l.levelId === "level_autochess_enemy_data",
    };
  };

  const mapLevels = levels.map(toMapLevel);
  const rounds = levels
    .filter((l) => !isTerrainBoard(l.levelId))
    .map(toMapLevel)
    .sort(
      (a, b) =>
        minRoundOf(a.appearances) - minRoundOf(b.appearances) || a.levelId.localeCompare(b.levelId),
    );

  const terrains = [...terrainIdToGroup.values()].sort((a, b) =>
    a.terrainLabel.localeCompare(b.terrainLabel, "zh-Hans-CN"),
  );

  const modes: ModeOption[] = Object.keys(file.battleData ?? {})
    .filter((mode) => !isHiddenMode(mode))
    .map((mode) => ({
      mode,
      label: modeLabelOf(mode),
    }));

  return { levels: mapLevels, terrains, rounds, modes };
}

/**
 * 某一回合在指定模式下该用哪张关卡。
 *
 * 普通回合每个模式只有一张；**首领关（14/15）有多张候选**，而每张 `h07_XX` / `h08_XX` 只对应
 * 一个 `bossId`（`battleData[mode][round][i].bossId`）—— 本局首领是开局就确定的，地图因此
 * 也跟着它，不能永远取候选里的第一张（那会让回合 14 一律显示 `boss_1` 的 `h07_01`）。
 *
 * @param bossId 本局首领；没选 / 不在这一关的候选池里 → 退回候选里的第一张
 */
export function levelForRound(
  rounds: readonly MapLevel[],
  mode: string,
  round: number,
  bossId: string | null = null,
): MapLevel | null {
  const hit = (l: MapLevel, matchBoss: boolean) =>
    (l.appearances ?? []).some(
      (a) =>
        a.mode === mode &&
        a.rounds.includes(round) &&
        (!matchBoss || (bossId !== null && (a.bossIds ?? []).includes(bossId))),
    );
  const candidates = rounds.filter((l) => hit(l, false));
  if (candidates.length <= 1 || !bossId) return candidates[0] ?? null;
  return candidates.find((l) => hit(l, true)) ?? candidates[0];
}

/** 关卡 id 的短名（`level_act3autochess_h07_04` → `h07_04`），用于界面上标「这是哪张图」。 */
export function stageShortId(level: Pick<MapLevel, "levelId"> | null | undefined): string {
  if (!level) return "";
  return level.levelId.replace(/^level_/, "").replace(/^act\dautochess_/, "");
}

/** 关卡在所有模式里出现过的最小回合号（用于 rounds 排序），无出场时为 Infinity。 */
function minRoundOf(apps: LevelAppearance[]): number {
  let min = Number.POSITIVE_INFINITY;
  for (const a of apps) for (const r of a.rounds) min = Math.min(min, r);
  return min;
}

function levelLabel(l: LevelSummary): string {
  const id = l.levelId.replace(/^level_/, "");
  if (id === "autochess_enemy_data") return "核心数据模板（非地图）";
  if (/^act\dautochess_tr/.test(id)) return `教学 ${id.replace(/^act\dautochess_tr/, "")}`;
  if (/escaped_single/.test(id)) return "逃脱·单人";
  if (/escaped_multi/.test(id)) return "逃脱·多人";
  const boss = id.match(/h0?7_(\d{2})/);
  if (boss) return `最终首领 boss_${Number(boss[1])}`;
  const hid = id.match(/h08_(\d{2})/);
  if (hid) return `隐藏首领 boss_${Number(hid[1]) + 7}`;
  return `[${l.folder === "act2autochess" ? "下半" : "盟约"}] ${id}`;
}

// ---- WALK 路线寻路 ----
// 地面可走格：道路(tile_road) + 地面(tile_floor) + 可通行的特殊地形
// （活性源石 tile_infection / 深水区 tile_deepsea / 沼泽 tile_mire / 排气格栅 tile_smog）。
// 起点允许落在 tile_start（出怪点）等任意格，终点允许落在 tile_end（目标点）等任意格；
// tile_telin/tile_telout（传送）在显示裁剪区之外，不参与寻路。

export const WALKABLE_TILE_KEYS: ReadonlySet<string> = new Set([
  "tile_road",
  "tile_floor",
  "tile_infection",
  "tile_deepsea",
  "tile_mire",
  "tile_smog",
]);

function tileKeyAt(level: MapLevel, r: number, c: number): string | null {
  if (r < 0 || r >= level.mapRows || c < 0 || c >= level.mapCols) return null;
  return level.tiles[level.map[r][c]]?.tileKey ?? null;
}

function isWalkableTile(level: MapLevel, r: number, c: number): boolean {
  const k = tileKeyAt(level, r, c);
  return k !== null && WALKABLE_TILE_KEYS.has(k);
}

/** 沿可走格（WALKABLE_TILE_KEYS）BFS；返回 start→…→end 的格子序列，不可达返回 null。
 *
 * `blocked` = 额外禁止通行的格子（**手维护的障碍表**，见 `public/data/map_obstacles.json`：
 * 游戏关卡数据里那些格子是 `tile_road / passableMask=ALL`，但实机美术上摆着箱子之类的地面障碍，
 * 只能人工登记）。起终点本身即使是障碍格也放行 —— 那是关卡数据给的坐标。
 *
 * ⚠️ 实现是**共用内核** `src/gridPath.ts::bfsGridPath`（「关卡信息」页波次播放也用它）。
 * 这里只把 `MapLevel` 的瓦片白名单翻译成谓词、再把结果转回 `RoutePoint`。
 */
export function findGroundPath(
  level: MapLevel,
  start: RoutePoint,
  end: RoutePoint,
  blocked?: ReadonlySet<number>,
): RoutePoint[] | null {
  const path = bfsGridPath(
    {
      rows: level.mapRows,
      cols: level.mapCols,
      walkable: (r, c) => isWalkableTile(level, r, c),
      blocked,
    },
    [start.row, start.col],
    [end.row, end.col],
  );
  return path ? path.map(([row, col]) => ({ row, col })) : null;
}

/** 手维护的障碍格（`MapObstacleCell[]`）→ BFS 用的编码集合（`row * mapCols + col`）。 */
export function obstaclesOf(level: MapLevel, cells: ReadonlyArray<{ row: number; col: number }>): Set<number> {
  const out = new Set<number>();
  for (const c of cells) {
    if (c.row < 0 || c.row >= level.mapRows || c.col < 0 || c.col >= level.mapCols) continue;
    out.add(c.row * level.mapCols + c.col);
  }
  return out;
}

/** spawn.routeIndex → 路线：下标指向 level.routes[]（extraRoutes 不参与 spawn 引用）；越界返回 null 由调用方跳过。 */
export function resolveRouteByIndex(level: MapLevel, routeIndex: number): NormalizedRoute | null {
  if (routeIndex >= 0 && routeIndex < level.routes.length) return level.routes[routeIndex];
  return null;
}

// ---- 渲染辅助 ----
// 此处的 NormalizedRoute 坐标已统一为「地图数组坐标」（row 0 = 顶，col 0 = 左），
// 因此渲染直接按 top-left 映射，无需再翻转（翻转已在 normalizeRoute 完成）。

export function routePoints(r: NormalizedRoute): string {
  const pts = [r.start, ...r.checkpoints, r.end];
  return pts
    .filter((p) => p && Number.isFinite(p.col) && Number.isFinite(p.row))
    .map((p) => `${p.col * CELL + CELL / 2},${p.row * CELL + CELL / 2}`)
    .join(" ");
}

// ---- 路线 → 行走段 / 行为事件（按 checkpoint 的 type 拆，见 docs/research/地图_出怪与模式解析.md §3.5）----

export type RouteLegKind = "MOVE" | "PATROL_MOVE" | "END" | "TELEPORT";

export interface RouteLeg {
  from: RoutePoint;
  to: RoutePoint;
  /** `MOVE`/`END` = 沿地形走；`PATROL_MOVE` = 走（往返巡逻）；`TELEPORT` = 消失 → 落地，不走路（画跳跃段）。 */
  kind: RouteLegKind;
}

/** 带坐标的行为事件（等待 / 消失 / 落地），用来在地图上打标记。 */
export interface RouteEvent {
  type: RouteStepType;
  point: RoutePoint | null;
  time: number | null;
}

const samePoint = (a: RoutePoint, b: RoutePoint) => a.row === b.row && a.col === b.col;

/**
 * 把一条路线拆成行走段 + 传送段：
 * - `MOVE` / `PATROL_MOVE` / `END`：从「当前所在点」走到该点（走不通时由调用方画跳跃虚线）；
 * - `WAIT_FOR_SECONDS`：原地不动，不产生段；
 * - `DISAPPEAR`：停住（记住消失位置），`APPEAR_AT_POS`：从该点重新开始走，
 *   两者成对时给一段 `TELEPORT`（渲染成跳跃虚线），没有成对就不产生段；
 * - `UNKNOWN`（老产物没有 type）：保守当成 `MOVE`，与改造前的画法一致。
 */
export function routeLegs(route: NormalizedRoute): RouteLeg[] {
  const legs: RouteLeg[] = [];
  let cursor: RoutePoint | null = route.start ?? null;
  let gone: RoutePoint | null = null;
  for (const s of route.steps) {
    const p = s.point;
    switch (s.type) {
      case "MOVE":
      case "PATROL_MOVE":
        if (p) {
          if (cursor && !samePoint(cursor, p)) legs.push({ from: cursor, to: p, kind: s.type });
          cursor = p;
        }
        break;
      case "WAIT_FOR_SECONDS":
        break; // 原地等，不动
      case "DISAPPEAR":
        gone = p ?? cursor; // 没给坐标就在原地消失
        cursor = null;
        break;
      case "APPEAR_AT_POS":
        if (p) {
          if (gone && !samePoint(gone, p)) legs.push({ from: gone, to: p, kind: "TELEPORT" });
          cursor = p;
        }
        gone = null;
        break;
      default: // UNKNOWN：老产物（没有 type）按「走过去」处理
        if (p) {
          if (cursor && !samePoint(cursor, p)) legs.push({ from: cursor, to: p, kind: "MOVE" });
          cursor = p;
        }
    }
  }
  if (cursor && route.end && !samePoint(cursor, route.end)) legs.push({ from: cursor, to: route.end, kind: "END" });
  return legs;
}

/** 路线上的行为事件（等待 / 消失 / 落地）；地图标记与文案都用它。 */
export function routeEvents(route: NormalizedRoute): RouteEvent[] {
  return route.steps
    .filter((s) => s.type === "WAIT_FOR_SECONDS" || s.type === "DISAPPEAR" || s.type === "APPEAR_AT_POS")
    .map((s) => ({ type: s.type, point: s.point, time: s.time }));
}

// ---- 路径点（敌人真正落脚的点，按先后顺序；界面上的 ①②③ 就是它）----

export type RouteWaypointKind = "START" | "MOVE" | "PATROL_MOVE" | "APPEAR_AT_POS" | "END";

export interface RouteWaypoint {
  point: RoutePoint;
  kind: RouteWaypointKind;
}

/**
 * 路线的落脚点序列：起点 → 每个 `MOVE` / `PATROL_MOVE` / `APPEAR_AT_POS` → 终点。
 * `WAIT_FOR_SECONDS` / `DISAPPEAR` 是行为不是落脚点，不进这个序列；
 * 连续落在同一格的重复点合并（巡逻路线里常见：`PATROL_MOVE(9,5)` 后面跟 `MOVE(9,5)`）。
 */
export function routeWaypoints(route: NormalizedRoute): RouteWaypoint[] {
  const raw: RouteWaypoint[] = [];
  if (route.start) raw.push({ point: route.start, kind: "START" });
  for (const s of route.steps) {
    if (!s.point) continue;
    if (s.type === "MOVE" || s.type === "PATROL_MOVE" || s.type === "APPEAR_AT_POS") {
      raw.push({ point: s.point, kind: s.type });
    }
  }
  if (route.end) raw.push({ point: route.end, kind: "END" });
  const out: RouteWaypoint[] = [];
  for (const w of raw) {
    const prev = out[out.length - 1];
    if (prev && samePoint(prev.point, w.point)) continue;
    out.push(w);
  }
  return out;
}

/** 路线的一句话说明（含路径点数 / 巡逻 / 传送 / 等待次数），给界面上的悬停文案用。 */
export function routeStepSummary(route: NormalizedRoute): string {
  const n = (t: RouteStepType) => route.steps.filter((s) => s.type === t).length;
  const waits = route.steps.filter((s) => s.type === "WAIT_FOR_SECONDS");
  const parts: string[] = [`${routeWaypoints(route).length} 个路径点`];
  if (n("PATROL_MOVE")) parts.push(`巡逻 ${n("PATROL_MOVE")} 点`);
  if (n("APPEAR_AT_POS")) parts.push(`传送 ${n("APPEAR_AT_POS")} 次`);
  if (n("DISAPPEAR") && !n("APPEAR_AT_POS")) parts.push(`消失 ${n("DISAPPEAR")} 次`);
  if (waits.length) parts.push(`等待 ${waits.map((s) => `${s.time ?? "?"}s`).join("/")}`);
  return parts.join(" · ");
}

export function pathPoints(path: RoutePoint[]): string {
  return path.map((p) => `${p.col * CELL + CELL / 2},${p.row * CELL + CELL / 2}`).join(" ");
}

export function routeColor(mode: string): string {
  return mode === "FLY" ? "#ff9e38" : "#58b8d8";
}

export const ROUTE_MODE_LABEL: Record<string, string> = {
  FLY: "飞行",
  WALK: "地面",
  E_NUM: "占位",
};
