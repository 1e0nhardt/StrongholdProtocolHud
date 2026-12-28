/**
 * 出怪识别（只读游戏内存）的**内核**：把 Rust 读回来的整局排期换成 HUD 能画的东西。
 *
 * 数据从哪来：`src-tauri/src/memrounds.rs` 只读扫一遍游戏堆，把
 * `SceneRoundEnemyData.RoundEnemy` 全部读出来（字段见下），之后每 500 ms 点读、变了就广播
 * `rounds-update`。**这不是 OCR**，也不是截图猜的 —— 是游戏自己摆进场景里的那张表（ADR-0042）。
 *
 * 一行（Rust `LiveRound`）就是一条原始记录：
 * ```
 * { key: "enemy_1195_sfyin", count: 5, action: 3, type: 3 }
 * ```
 *   · `type` 是 **1 起下标**，顺序取自 `specialEnemyRandomTypeDict` 的 key 序
 *     （1 SPECIAL / 2 FLY / 3 TIMES / 4 ELEMENT / 5 DOT / 6 INVISIBLE / 7 REFLECTION /
 *      8 CRITIC / 9 REBORN）—— 实测定案，`dump.cs` 里的 `AutoChessSpecialEnemyType` 是旧顺序；
 *   · 同一回合会有多条（不同 `action`，也就是排期里的不同动作），**只数要按 key 相加**；
 *   · 一局里 `SPECIAL` 固定占 6 个回合，本局抽中的 3 类各占 3 个回合 —— 15 个回合铺满。
 *
 * 这个文件只管**解释**，不管取数、不管记账：
 *   · `autoMarksOf` = 每回合属于哪一类（填「回合计数」表里还没手记的格子）；
 *   · `pickedTypesOf` = 本局抽中的那 3 类（拿得到 3 个才返回，否则不猜）；
 *   · `compositionOf` / `countsOfRound` = 本回合实际出到什么、各几只。
 */

import type { AutochessEnemiesFile } from "@kit/dataTypes";
import type { SeasonCheck } from "./api";
import {
  HUD_FIRST_ROUND,
  HUD_LAST_BOSS_ROUND,
  PICKED_ENEMY_TYPES,
  SPECIAL_ENEMY_TYPE,
} from "./hudModel";

/**
 * 识别阶段：`idle` 没跑 / 没找到表，`scanning` 正在扫堆，`live` 在点读，`error` 读不了，
 * `done` 本局已结算、对局记录已落盘，扫描自己收工（ADR-0052）。
 */
export type LivePhase = "idle" | "scanning" | "live" | "done" | "error" | "build";

/** 一条原始出怪记录（Rust `memrounds::LiveRound`）。 */
export interface LiveRoundEntry {
  /** 敌人 id（`enemyKey`，如 `enemy_1195_sfyin`） */
  key: string;
  /** 这一条出几只 */
  count: number;
  /** 同一回合里的第几个动作（稳定排序用，别拿去当「第几波」） */
  action: number;
  /** `enemyType`：1 起下标（见文件头） */
  type: number;
}

/** Rust 推过来的整份状态（`rounds_state` / `rounds-update` 是同一个形状）。 */
export interface LiveRounds {
  phase: LivePhase;
  /** 后台线程在跑吗 */
  running: boolean;
  /** 助手本身提权了吗（没提权读不了游戏内存） */
  elevated: boolean;
  pid: number | null;
  /** 选中的对象组（诊断用，每次运行都不同） */
  classAddr: string | null;
  /** 扫一次花了多久（毫秒） */
  scannedMs: number;
  /** 回合号（`"1"`…`"15"`）→ 这一回合的原始记录 */
  rounds: Record<string, LiveRoundEntry[]>;
  /** **战场状态**（阶段 / 回合 / 倒计时 / 玩家 / 漏怪）；不在对局里是 null。ADR-0043 */
  status?: LiveStatus | null;
  /** **本局场景数据**（禁用盟约 / 首领 / selfIndex）；准备阶段就有。ADR-0045 */
  scene?: LiveScene | null;
  /**
   * **本回合的自战排期 + 悬赏**（应出 / 额外悬赏怪 / 机变候选）。ADR-0048 §9。
   *
   * 读不到是 `null` —— 前端退回档位表猜；读到就以它为准（见 `expectedOfRound`）。
   */
  bounty?: LiveBounty | null;
  /**
   * **本局战场**（两位编号，`"03"`；ADR-0044 §8）：Rust 数堆里 `level_act3autochess_mNN`
   * 的出现次数定出来的 —— 当前那张在堆里数量最多且在增长，上一局的残留只会变少。
   * `null` = 还没算出来（那时退回「本局页识别」写进 `HudRun.battlefieldNo` 的那一份）。
   */
  battlefield?: string | null;
  /** **对局记录**（每人策略 / 每回合布阵与盟约人数 / 漏怪明细）。ADR-0047 */
  records?: Records | null;
  /** **这一局的会话**（开始 / 结束时间 + 阶段 + 结算那份 JSON 的路径）。ADR-0050 */
  session?: LiveSession | null;
  /**
   * **数据包与这一局的赛季对不对得上**（ADR-0187）。读时现算（Rust 侧不进状态机），
   * 与 `phase` 无关：扫描线程该干什么还干什么，只是跨赛季会重排的表不再查名字。
   */
  season?: SeasonCheck | null;
  /**
   * **匹配到人 / 选策略**那一段的 4 位玩家（昵称 + 策略）。
   *
   * 与对局记录分开：这 4 份比本局身份对象出现得早，但**不能当身份**（上一局那 4 份还活着，
   * 会污染重扫）。它只是「先让你看到跟谁打、各自什么策略」；进对局后清空，由 `records` 接管。
   */
  lobbyPlayers?: LiveLobbyPlayer[] | null;
  /**
   * 本回合敌人的四维实测值（内存读数，Rust 采样线程填；没在战斗里 / 没采到 = `[]`）。
   *
   * **不上屏**（ADR-0101）：只用来发现异常 —— 拿到之后**必须**和 `enemyStatsRound` 一起用
   * （回合对不上时那个数属于别的回合），比的是同一回合的预测值（`HudApp.predictedStatsOf`）。
   */
  enemyStats?: LiveEnemyStat[] | null;
  /** 上面那份数据属于哪个回合（1~15；null = 没有） */
  enemyStatsRound?: number | null;
  /** 上一次采样时刻（unix 毫秒；0 = 还没采过） */
  enemyStatsAt?: number;
  /**
   * **一局结束过一次就 +1**（结算落盘、或扫到「已经落过盘的上一局」时）。
   *
   * 用它而不是 `phase === "done"` 当「该清场了」的信号，是因为 `phase` 可能一直是 `done`
   * （上一局结束后没点启动），那时再结束一局不会产生变化 → 前端会漏掉一次清场。
   * 计数器只增不减，前端每看到 +1 清一次，幂等且不漏。
   */
  endedSeq?: number;
  error: string | null;
  note: string | null;
}

/** 一个玩家的运行时状态（`AutoChessBattlePlayerRuntimeInfo`）。 */
export interface LivePlayer {
  /** 玩家序号（1 起） */
  uid: number;
  hp: number;
  /** 商店等级 */
  shopLv: number;
  /** 已出局 */
  finish: boolean;
  /** 在线 */
  connect: boolean;
  /** `AutoChessPlayerGameStateType` */
  state: number;
  /**
   * **服务端统计的「玩家对领袖伤害」**（`AutoChessBattlePlayerRuntimeInfo.bossDamage`）。
   *
   * 服务端自己给每位玩家算的总伤害 —— 比榜单前三全，比客户端表准（ADR-0204 §16）。
   */
  bossDamage?: number;
}

/** 一局对局当下的战场状态（`AutoChessBattleSceneStatus`）。 */
export interface LiveStatus {
  /** `AutoChessGameStateType` */
  state: number;
  /** 第几回合（1~15） */
  round: number;
  /** 这一阶段的截止时刻（**Unix 秒**；0 = 服务端没给） */
  forceEnd: number;
  players: LivePlayer[];
  /** **联防**战斗里漏掉的敌人条数 */
  escaped: number;
  /** 自战本回合的应出 / 已杀 / 已漏（这一版还没接上，恒 0） */
  selfTotal: number;
  selfKilled: number;
  selfEscaped: number;
  /**
   * **本回合击杀数**（`BattleStats.enemyStats` 里 `HP_ZERO` 的计数之和，排除 `isInvalidKilled`）。
   *
   * 不要用 `killedEnemiesCnt@0x10`：那一格在卫戍模式里从不写（ADR-0130）。
   */
  kills?: number;
  /** 本回合漏怪数（同一张表里的 `REACH_EXIT` 之和） */
  enemyEscaped?: number;
  /** 本回合遭遇计数（`ENCOUNTER` 之和） */
  enemyEncountered?: number;
  /** 选中对象地址（诊断用） */
  addr: string;
  /** 这份数据是**指针链**读出来的（`AutoChessBattleSceneData`，ADR-0054）还是扫堆找出来的 */
  chain?: boolean;
  /**
   * **首领回合的干员输出**（ADR-0116；`AutoChessBattleStatusDataModel.bossDamageList`）。
   *
   * 游戏自己在领袖战右侧画的那块「伤害排行」就是这份数据 —— 空 = 不是首领回合 / 还没读到。
   */
  bossDamage?: LiveBossDamageRow[];
  /** 上面那份的伤害合计（全队对领袖造成的伤害） */
  bossTotal?: number;
  /** 领袖的**总生命**（本回合见到的 `BossBattleData.bossHp` 最大值；0 = 没读到） */
  bossHp?: number;
  /**
   * **领袖血条的剩余比例**（`BossBattleRoundStatus.bossHpRatio`，0~1；`-1`/缺省 = 没读到）。
   *
   * 服务端同步下来的那一格，和 `bossDamage` 每行百分比同一个分母 —— 但它**不分谁打的**，
   * 只说明「一共打掉了多少」（ADR-0204 §4）。
   */
  bossHpRatio?: number;
  /**
   * **上行算出来的「每棋子对领袖伤害」**（ADR-0204 §9；协议 `341` 里 `operate == 3` 的那些）。
   *
   * 与 `bossDamage`（榜单前三）互补：这份**不截断**，`inst` 能落到具体棋子，`bySrc` 还能把
   * 「没有施放者的伤害」单独拎出来。空 = 这一回合没收到。
   */
  bossHits?: LiveBossHit[];
  /**
   * **每位玩家**对领袖造成的伤害（`ScenePlayerData.bossDamageRatio`，ADR-0116 §4）。
   *
   * 游戏只保留前三名干员的榜单，但每位玩家的总伤害是另一格 —— 想看"谁打得多"看这份。
   */
  bossPlayers?: LiveBossPlayerDamage[];
  /**
   * **逐事件聚合的伤害对**（`BattleLogger.m_logs`，ADR-0116 §6）：所有干员 × 所有目标。
   *
   * 与 `bossDamage`（榜单前三）互补；上游按 `(干员, 目标)` 累加，目标是不是首领由前端对。
   */
  battlePairs?: LiveDamagePair[];
  /**
   * **本回合每名干员的总输出**（`LiveStatus.charOutput`，ADR-0116 §8）。
   *
   * 来源是客户端 `BattleStats.charAdvancedStats`：每场战斗各自维护，所以每个作战回合都有；
   * 口径是「打所有敌人」含小怪，覆盖的是本客户端模拟到的那套阵容。
   *
   * 备战 / 结算期间不清空 —— 那时它还是**上一场**那份，回合号看 `charOutputRound`（ADR-0123）。
   */
  charOutput?: LiveCharOutput[];
  /** `charOutput` 属于哪一回合（0 = 没有；备战期间仍显示上一场，就是它的回合号）。 */
  charOutputRound?: number;
  /**
   * 本场战斗的游戏时钟（秒；`BattleController.m_realPlayTime`，ADR-0160）；0 / 缺省 = 没读到。
   * 实况输出卡的 DPS = `charOutput` 的伤害 ÷ 这个数。
   *
   * ⚠️ 真实秒（不跟倍速走）；DPS 实际用 `gameSecs`（ADR-0163）。
   */
  battleSecs?: number;
  /**
   * 本场战斗的**游戏内时长**（秒；`s_fixedPlayTime`，ADR-0163）；0 / 缺省 = 没读到。
   * 实况输出卡的 DPS 分母。
   */
  gameSecs?: number;
  /**
   * **正在看谁**（`AutoChessObModel.m_playerViewIndex`；0 = 没读到）。
   *
   * 视角切到队友时客户端会把他那一场的统计改进我们这条 `BattleStats`（ADR-0123 §3.7），
   * 所以后端在这段时间**停读**输出表 —— 卡上保持的是自己视角下最后一次的数。
   */
  viewIndex?: number;
}

/** 一名干员本回合的总输出（`LiveStatus.charOutput` 的元素）。 */
export interface LiveCharOutput {
  /** 干员（`char_*`） */
  charId: string;
  /** 总输出（含小怪） */
  damage: number;
  /**
   * **单次最高的一击**（`outputDamageRange@0x10`，ADR-0146）。
   *
   * 客户端记的是 `Vector2(min, max)`：伤害按掉血的符号约定是负数（`[-912, 0]`），
   * 治疗那种正向峰值落在 `max`；后端两边取绝对值再取大的。`0` / 缺省 = 还没读到。
   */
  maxHit?: number;
  /**
   * **按伤害类型分桶**（`outputDamageByTypeTotal@0x38`，ADR-0136）。
   *
   * 槽位顺序 = `DamageType`：`0 NONE / 1 物理 / 2 法术 / 3 真实 / 4 治疗 / 5 元素`。
   * 空 = 这一拍没读到；只进悬停与落盘，不进卡片正文。
   */
  byType?: number[];
  /**
   * **其中来自召唤物 / 装置的伤害**（ADR-0203）：`damage` 里已经并进来的那部分。
   * 0 / 缺省 = 这名干员这一场没有召唤物、装置参与。
   */
  summon?: number;
}

/** 一次伤害聚合：某干员打某敌人的累计（`LogItem` 的 `MODIFY_HP` 事件）。 */
export interface LiveDamagePair {
  /** 出手干员（`char_*`） */
  source: string;
  /** 目标（`enemy_*`） */
  target: string;
  damage: number;
}

/** 一位玩家对领袖造成的伤害（`ScenePlayerData.bossDamageRatio`）。 */
export interface LiveBossPlayerDamage {
  uid: number;
  /** 占领袖总生命的比例（0~1） */
  ratio: number;
  /** 换算成伤害 */
  damage: number;
}

/** 首领回合里一名干员对领袖造成的伤害（Rust `LiveBossDamageRow`）。 */
export interface LiveBossDamageRow {
  /** 玩家序号（1~4） */
  uid: number;
  /** 棋子 id（`chessIdentifier` 整数，查 `autochess_chesses.json` 的 `identifier`） */
  chess: number;
  /** 对领袖造成的伤害（累计） */
  damage: number;
}

/**
 * **一次「对领袖的伤害」按棋子聚合**（ADR-0204 §9，上行协议 `341` 里 `operate == 3`）。
 *
 * `inst` 与布阵里的 `chess[].inst` 同一套编号；`bySrc` 是
 * `[UNKNOWN, CHAR, TRAP, NOSOURCE_CHAR]` 四种来源的伤害分桶 —— `NOSOURCE_CHAR` 就是
 * 「没有施放者」的那部分（客户端不写进 `charAdvancedStats` 的那类）。
 */
export interface LiveBossHit {
  /** 打出这一击的玩家（1~4） */
  player: number;
  /** 棋子实例号（布阵 `chess[].inst`） */
  inst: number;
  /** 对领袖的累计伤害 */
  damage: number;
  /** 命中次数 */
  hits: number;
  /** 单次最大的一击 */
  maxHit?: number;
  /** 每击伤害直方图（16 桶，边界见 Rust `netsniff::HIT_EDGES`） */
  buckets?: number[];
  /** 按来源分桶：`[UNKNOWN, CHAR, TRAP, NOSOURCE_CHAR]` */
  bySrc: number[];
}

/**
 * 一只敌人在内存里的**实测四维**（`Enemy.Attributes.m_cachedData`，Rust 侧 Q32.32 解出来的最终值）。
 *
 * 采样由 Rust 的线程在 debug 构建自动跑（ADR-0058 §11 / ADR-0243）；**读数不上屏**，
 * 只在对不上图鉴 × 加成时留一行日志（ADR-0101）。
 *
 * 为什么一定要带 `enemy_stats_round`：敌**只在自己出生的那一回合被模拟**，倍率跟着出生回合走，
 * 所以不同回合读到的同一只敌人不是一个数（研究文档 §12.8）。
 */
export interface LiveEnemyStat {
  /** 敌人 id（`enemy_1116_liprr`） */
  enemyId: string;
  /** 生命上限（内存实测，含回合加成） */
  maxHp: number;
  /** 攻击（内存实测，含回合加成） */
  atk: number;
  /** 防御（不随回合缩放） */
  def: number;
  /** 法抗（不随回合缩放） */
  res: number;
  /** 移动速度（`m_cachedData[6]` 最终计算值；移速加成只在这一份里） */
  moveSpeed: number;
  /** 攻击速度（`m_rawData[7]`；100 为图鉴基准） */
  attackSpeed: number;
  /** 采样时的当前生命（判断"确实活着"用） */
  hp: number;
  /** 本回合见到几只这种敌人 */
  n: number;
}

/**
 * **本局场景数据**（`SceneGameData`，ADR-0045）：服务端在匹配成功那一刻就下发，
 * **准备阶段也有** —— 和 `LiveStatus`（进作战后每拍更新）不是一回事。
 *
 * 现在接了三样：`bannedBonds`（禁用盟约，替代 OCR 那条）、`bossId` / `hiddenBossId`
 * （游戏状态块那两枚首领卡，隐藏首领还没读到就写「？？？」，2026-11-24）；
 * `modeId` / `selfIndex` / `stageSeed` 先透传，等按实机难度切加成时再用。
 */
export interface LiveScene {
  /** `mode_multi_abyss`（HUD 现在仍写死模式） */
  modeId: string | null;
  bossId: string | null;
  hiddenBossId: string | null;
  stageSeed: number;
  /** 「自己」是 4 人里的哪一个（1~4） */
  selfIndex: number;
  /** 本局**禁用**的盟约 id（10 条） */
  bannedBonds: string[];
  /** 选中对象地址（诊断用） */
  addr: string;
}

// ---------------------------------------------------------------------------
// 网络旁路：`300 AllStateSyncDn`（ADR-0059）
//
// 这一批是「开局常量」：进局第一帧服务端一次发全，之后不再变。以前它们分散在内存的
// `SceneGameData`（禁用盟约 / 首领）和 OCR（识别按钮）里，现在可以由网络旁路直给。
// Rust 侧见 `src-tauri/src/netsniff.rs`。
// ---------------------------------------------------------------------------

/** 一条「某盟约下被禁用的干员」（`BannedUnit`）：服务端每人一份给。 */
export interface NetBannedUnit {
  /** 盟约 id（`yanShip` 等，与 `autochess_bonds.json` 同源） */
  bondId: string;
  /** 这条盟约下被禁用的棋子 `identifier`（查 `autochess_chesses.json`） */
  chessIdentifiers: number[];
}

/** 一位玩家（`AutoChessBattlePlayerStaticInfo` 里 HUD 用得到的那几项）。 */
export interface NetPlayer {
  /** 玩家序号（1~4） */
  index: number;
  /** 服务端 uid（字符串，可能带前导 0） */
  uid: string;
  /** 策略（`band_substitute` 这种） */
  bandId: string;
  /** 昵称（空串 = 没读到） */
  nick: string;
  /** 这一位的禁用干员分组（10 条，与 `bannedBonds` 同名） */
  bannedUnits: NetBannedUnit[];
  /**
   * 这一位的**自选（DIY）棋子 → 真实干员**（抓包 `300` 的 squad，ADR-0115）。
   *
   * 自选棋子在静态数据里是空壳（`charId` / `charName` 都空），谁把哪个干员放进第几号自选位
   * 只有这份知道，而且**每人一份**。老存档没有这一格 → 缺省空数组。
   */
  diy?: NetSquadUnit[];
}

/** 「棋子 → 真实干员」一条（自选位用；`chess_char_5_diy2_a` → `char_1035_wisdel`） */
export interface NetSquadUnit {
  chessId: string;
  charId: string;
}

/**
 * **本局开局常量**（抓包 `300` 解出来的全部）。
 *
 * 与 `LiveScene`（内存读的 `SceneGameData`）**字段重叠但不完全一样**：这里多了
 * `stageId`（战场编号的权威来源）、`enemyTypes`（本局 3 类特训）、`players`（名单 + 每人
 * 禁用干员），而 `LiveScene` 多了 `addr`（扫堆诊断）。
 */
export interface NetScene {
  /** `mode_multi_abyss` */
  modeId: string;
  /** 战场关卡 id：`act3autochess_m03` */
  stageId: string;
  bossId: string;
  hiddenBossId: string;
  stageSeed: number;
  /** 「自己」是 4 人里的哪一个（1~4） */
  selfIndex: number;
  bannedBonds: string[];
  /** 本局抽中的 3 类特训（`ELEMENT` / `TIMES` / `REBORN`） */
  enemyTypes: string[];
  players: NetPlayer[];
  /** `sceneDetail` 头（进局时就与 `302` 对得上） */
  state: number;
  round: number;
  /** 收到这一刻（unix 秒） */
  gotAt: number;
  src: string;
}

/** 机变 / 悬赏决策的一张候选（Rust `NetBountySlot`，来自 `302` 的 `specialPreparation`）。 */
export interface NetBountySlot {
  /** 载荷键（`autochess_bounties.json` 的 `key`）：`enemyeffect_15_6` 这种 */
  unitId: string;
  /** 屏上第几格（0 起） */
  slotId: number;
  /** 价格（本季实测全是 0） */
  price: number;
}

/** 「谁选了第几张」（Rust `NetBountyPick`）。`choice < 0` = 还没选。 */
export interface NetBountyPick {
  uidIndex: number;
  choice: number;
}

/**
 * **机变 / 悬赏决策的候选**（`302.specialPreparation`，ADR-0061）。
 *
 * 这是 HUD 的悬赏候选**唯一来源**（用户 2026-11-28：「不用 ocr 兜底，hud 中尽量不要再用 ocr」）：
 * `slots` 是服务端下发的 6 张卡，`unitId` 直接查 `autochess_bounties.json`。
 * `null` / 空 = 这局还没到悬赏档（R3 之前）或没抓到。
 */
export interface NetBounty {
  /** 这一屏出现在第几回合（R3 / R9 / R11） */
  round: number;
  slots: NetBountySlot[];
  picks: NetBountyPick[];
  /** `enemy_initial_4` / `bossInitial_2` / `hardbuff_select_3` */
  spId: string;
  /** 选择截止（unix 秒） */
  finTs: number;
  /** 与 `NetScene.stageSeed` 对账用的种子 */
  seed: number;
  gotAt: number;
  src: string;
}

/** 抓包计数（诊断用）。 */
export interface NetStats {  frames: number;
  syncs: number;
  streams: number;
  /**
   * 收到的 IP 包总数（不管认不认得出协议）。
   *
   * `0` = **根本没收到包**（绑错网卡 / 没提权 / 防火墙）；
   * `> 0` 而 `frames = 0` = **收到了但断不出帧**（形状判定 / seq 重组）。诊断时先看这一格。
   */
  pkts: number;
  /**
   * 被判定为「我们的协议」的流数。
   *
   * 与 `frames` 合起来才能分流：`ours = 0` 是**一条都没认出来**；
   * `ours > 0` 而 `frames = 0` 是**认出来了但断不出帧**。
   */
  ours: number;
  /** 最近一次失败原因（空串 = 没失败） */
  lastError: string;
  /**
   * 最近一次断出帧的那条流（`"106.14.87.204:6101>192.168.1.60:3221"`）。
   *
   * 为什么要记：对局服务器的**端口是变的**（6101 / 6001 都见过），出问题第一件事
   * 就是看「到底哪条流被认成了我们的」。
   */
  lastStream: string;
  /** 这次绑了哪几张网卡（逗号分隔） */
  bound: string;
  /** 解出多少条悬赏候选（`302`）；`0` 而 `syncs > 0` = 这局还没到悬赏档 */
  bountySyncs?: number;
}

/** `net_state` 命令的返回。 */
export interface NetState {
  running: boolean;
  /** 机变 / 悬赏决策的候选（`302`；`null` = 还没到那一步 / 已结束） */
  bounty: NetBounty | null;
  scene: NetScene | null;
  stats: NetStats;
  /** 对局端口（6101） */
  port: number;
  /**
   * **这局结束了**（unix 秒；0 = 没有结束信号）。
   *
   * `300` 只在进局发一次，对局结束时服务端不发任何消息 —— 所以采集端在 6101 断开 /
   * 长时间无包时删掉 `scene.json` 并写 `ended.json`。前端看到它就清 `HudRun` 里的本局字段，
   * 否则**没开局时 HUD 还在显示上一局的首领 / 战场**。
   */
  endedAt: number;
}

/**
 * `act3autochess_m03` → `"03"`（战场两位编号）；认不出就是 `null`。
 *
 * 这是「本局战场」的**权威来源** —— 以前靠数堆里 `level_act3autochess_mNN` 字符串的出现次数
 * 来判断「哪一张在堆里数量最多且在增长」，是全 HUD 最脏的一处启发式。
 */
export function battlefieldOfStageId(stageId: string | null | undefined): string | null {
  const m = /(?:^|[_\W])m(\d{2})(?:\D|$)/.exec(stageId ?? "");
  return m ? m[1] : null;
}

/**
 * 本回合排期里的一条怪（Rust `LiveBountyEnemy`）：`selfBattleInfo.enemyInfos` 展开后的一行。
 *
 * `count` 是**这一条几只**（服务端那条的 `instIdList` 长度；链上那份一只一条、按
 * `(enemyId, action)` 合并）。把本回合所有 `count` 加起来就是「应出」。
 */
export interface LiveBountyEnemy {
  /** 敌人 id（`enemy_9006_actoxi` 这种） */
  enemyId: string;
  /** 同一回合里的第几个动作（稳定排序用） */
  action: number;
  count: number;
}

/**
 * **一位玩家**因悬赏额外加来的怪（`preparationStatus[uid].effectEnemies`）。
 *
 * 以前只挑「自己那条」用，于是「谁选的悬赏」这个信息被丢掉了 —— 这张表其实是每人一条的。
 */
export interface LiveBountyPlayer {
  /** 玩家序号（1~4） */
  uid: number;
  enemies: LiveBountyEnemy[];
}

/** 匹配到人 / 选策略那一段的 4 位玩家（`StaticScenePlayerData` 的昵称 + 策略）。 */
export interface LiveLobbyPlayer {
  /** 玩家序号（1~4） */
  uid: number;
  /** 昵称（读不到 = null） */
  name: string | null;
  /** 策略 id（`band_*`） */
  band: string | null;
}

/** 机变（选卡）的一个候选（`AutoChessBattleSpPrepareSlot` / 客户端 `ChooseStateSlot`）。 */
export interface LiveSpOption {
  /** 候选的 id（`unit_id` 那种；`spId` 是这一轮的档位名） */
  unitId: string;
  slotId: number;
  price: number;
}

/**
 * 机变（选卡）里**某一位玩家选了第几张**（Rust `LiveSpPick`）。
 *
 * 这是「谁选了那张悬赏」的**直接答案**（`playersQueue[].choice`），不是靠
 * `preparationStatus.effectEnemies` 反推 —— 所以纯增益类悬赏（不加怪）也能记到。
 * `choice` 是 `options` 的下标；`unitId` 已经换成卡 id（`enemyeffect_3_5_e`，
 * 与 `autochess_bounties.json` 的 `key` 同源），换不出来就是 `null`。
 */
export interface LiveSpPick {
  /** 玩家序号（1~4） */
  uid: number;
  /** 选了第几张（`options` 下标；-1 = 还没选） */
  choice: number;
  unitId: string | null;
  slotId: number;
}

/** 机变（选卡）现场（`AutoChessBattleSpPreparationInfo`，服务端那份）。 */
export interface LiveSpPrep {
  /** 这一轮悬赏档的 id（`enemyInitial` 这种；读不到 = null） */
  spId: string | null;
  options: LiveSpOption[];
  /** 轮到第几个玩家选 */
  curr: number;
  /** 选择截止（Unix 秒） */
  finTs: number;
  /** 谁选了第几张（按 uid 升序；空 = 还没读到） */
  picks: LiveSpPick[];
  /** 是不是「合作选择」一张（`isCoopSelection`） */
  coop: boolean;
}

/**
 * **本回合的自战排期 + 悬赏**（Rust `LiveBounty`，ADR-0048 §9）。
 *
 * 为什么不再按「R3/4/9/11 各加几只」猜：那是玩法规律，不是数据。内存里有权威答案：
 *   · `enemies` = 这一回合自己这边**要出的全部怪**（服务端已经把排期 Σ + 悬赏合并好）；
 *   · `extra` = 其中**因悬赏额外加的**那几只（`preparationStatus.effectEnemies`）；
 *   · `effects` = 已生效的悬赏效果 id（`specialEffects[].effectId`）；
 *   · `sp` = 机变选卡的候选 / 价格 / 轮到谁。
 *
 * `total === 0` 表示还没读到（不是「这回合不出怪」）。
 */
export interface LiveBounty {
  enemies: LiveBountyEnemy[];
  /** Σ `enemies[].count` = **应出**（0 = 还没读到） */
  total: number;
  extra: LiveBountyEnemy[];
  /**
   * `extra` 那一份**读到了吗**（ADR-0057）。
   *
   * `true` + `extra` 空 = 本回合**确实没有**额外悬赏怪（服务端那张表在、表是空的）；
   * `false` = 备战对象不在 / `effectEnemies` 那格对不上 —— 「没读到」不许说成「没有」。
   */
  extraKnown: boolean;
  extraTotal: number;
  effects: string[];
  /**
   * **每位玩家**因悬赏额外加来的怪（`preparationStatus` 每人一条，逐条读）。
   *
   * 这是「谁选了哪个悬赏」的可读证据：悬赏卡带 `enemyId`，两边一对就是那张卡。
   * 空 = 这一回合谁都没加怪（或没读到，用 `extraKnown` 区分）。
   */
  players?: LiveBountyPlayer[] | null;
  sp: LiveSpPrep | null;
  /** `status`（服务端整份状态）· `chain`（`AutoChessBattleSceneData` 的模块）· 空串 = 没读到 */
  src: string;
  addr: string;
}

/** **一局的会话**（Rust `LiveSession`）：开始 / 结束时间 + 阶段 + 结算那份 JSON。ADR-0050 */
export interface LiveSession {
  /** 开始时（Unix 秒；0 = 还没读到） */
  startedAt: number;
  /** 结束时（Unix 秒；0 = 还没结束 → HUD 上不画结束时间） */
  endedAt: number;
  /** 准备阶段 / 特训备战 / 备战 / 作战 / 联防作战 / 首领战 / 结算 / 结束 / 阶段N（口径见 `phaseLabelOf`） */
  phase: string;
  /** 结算那份 JSON 的路径（落盘成功后才有） */
  saved: string | null;
  /**
   * 这一局的**种子**（`SceneGameData.stageSeed`；0 = 还没读到）。
   *
   * 种子是复现一局的唯一钥匙（同一张图 + 同一个种子 = 同一套排期 / 敌方 / 禁用盟约），
   * 所以它跟记录一起落盘（文件名叫 `match-<时间>-<seed>-<地址>.json`），HUD 上也要能看到。
   */
  seed?: number;
}

// ---------------------------------------------------------------------------
// 对局记录（ADR-0047）：Rust 侧的 `Records` 原样推过来，字段名逐一对齐
// ---------------------------------------------------------------------------

/** 记录板上的一枚上阵单位（`RecChess`）：棋子 id + 站位 + 类型 + 实例。 */
export interface RecChess {
  /** `chess_char_4_010_1` 这种（名字 / 头像由 `autochess_chesses.json` 查） */
  id: string;
  /**
   * 站位（`ChessPositionInfo.position` 原值；-1 = 没读到）。
   *
   * **正数 = 场地格子（上阵）**，`0` = 没摆放，负数 = 整备区槽位（ADR-0107）。具体整数是游戏内部的
   * 网格坐标（`262152` = 行 4 列 8），界面**只判符号、不显示数字**。
   */
  pos: number;
  /**
   * 朝向（`ChessPositionInfo.direction` 的**原值**；`-1` / 老存档没有这一格 = 没读到）。
   *
   * 与 `pos` 同一张站位表、同一套自检（`posKnown`）；读到就原样留存，不由坐标推，
   * 界面暂不翻译、也不显示（ADR-0245）。
   */
  direction?: number;
  /**
   * 这只棋子的站位**读到了没有**（站位表里有它这一条）。
   *
   * `false` + 老存档没有这一格 → 界面退回「干员全画在布阵」的老口径（`splitChess`）：
   * 分不清「备战区」和「没读到」时，不拿猜测冒充上阵。
   */
  posKnown?: boolean;
  /** `AutoChessItemType`：0 干员 / 1 装备 / 2 法术 / 3 装置 */
  kind: number;
  /**
   * 本场实例 id（Rust `BaseChess.instId`；0 = 没读到）。
   *
   * 「同一张卡上了两只」只能靠它区分 —— 按 `(id, pos)` 去重会把两只并成一只
   * （2026-11-24 实机：复奏里两个卡达只画了一个）。
   */
  inst: number;
  /**
   * 装备 / 法术棋子**装在谁身上**（Rust 读 `CharChess.equipSlots`）：值 = 那只干员的 `inst`，
   * `0` = 没装（躺在备战区）。干员自己恒为 0。
   */
  carrier?: number;
  /** 载体的棋子 id（`carrier = 0` 时是空串） */
  carrierId?: string;
}

/** 一条盟约（`RecBond`）：**在场人数** / 人数达标布尔 / 客户端镜像的层数。
 *
 * ⚠️ `stack` 这个键名是老口径的遗留：它装的是**人数**，不是层数（ADR-0047 §3.3）。
 * 层数以服务端 `Records.bondLayers` 为准；11-24 构建起客户端镜像也带层数
 * （`persist` / `tmp` / `total`，见 ADR-0151 §3），只作兜底。
 */
export interface RecBond {
  id: string;
  /** 在场人数（键名沿用 `stack`） */
  stack: number;
  /** 人数是否达到 `activeCount`（客户端 `0x1C`，游戏自己算的达标布尔） */
  chars: number;
  /** 客户端 `0x20`：持久层数（`stackPersistCnt`） */
  persist: number;
  /** 客户端 `0x24`：本场临时层（`stackTmpCnt`） */
  tmp: number;
  /** 客户端 `0x28`：合计（持久 + 临时，游戏自己算的） */
  total: number;
  /** 客户端 `0x1C`：同 `chars`（保留旧键，界面不用） */
  active: boolean;
}

/** 某回合、某玩家的布阵与盟约。 */
export interface RecRound {
  round: number;
  chess: RecChess[];
  bonds: RecBond[];
  /**
   * 这一回合的**商店等级**（Rust `RecRound.shopLv`，最后一拍为准）。
   *
   * 用户 2026-11-29：每回合第一行要显示「商店等级」。老存档没有这一格 → `undefined`，
   * 界面照实不画（不拿整局最终值冒充）。
   */
  shopLv?: number;
  /**
   * 这一回合**第一次 / 最后一次**读到的生命（Rust `RecRound.hpStart` / `hpEnd`）。
   *
   * 用户 2026-12-01：「全员掉血的回合明细」—— 4 位玩家的生命每拍都在 `status.players` 里，
   * 两者之差就是这回合掉的血。老存档没有这两格 → `undefined`，不画。
   */
  hpStart?: number;
  hpEnd?: number;
  /**
   * 这一回合**掉了几点血**（Rust `RecRound.hpLost`：服务端按人按回合给的 `[uid, cost]`，
   * `status+0x68`）。比首末相减准 —— 回合切换那一拍客户端已经把血扣掉了，
   * 2026-12-01 实机 R7/R8 全员掉血就是这么漏显示的。`undefined` = 老存档 / 没读到。
   */
  hpLost?: number;
  /**
   * 这一回合**实际战斗时长**（秒；Rust `RecRound.battleSecs`，ADR-0159）。
   * `undefined` = 老存档 / 这一回合没打过（备战、结算不算）。
   */
  battleSecs?: number;
  /**
   * 这一回合**游戏内时长**（秒；Rust `RecRound.gameSecs`，ADR-0163）。DPS 的分母；
   * `undefined` = 老存档 / 没读到（老存档退回 `battleSecs`）。
   */
  gameSecs?: number;
}

/** 自己作战漏掉的一只（Rust `RecSelfEscape`：`337` 正文的 `enemyInstId` 反查出来的敌人）。 */
export interface RecSelfEscape {
  /** 敌人 id（反查不到 = 空串） */
  enemy: string;
  /** `enemyInstId`（0 = 正文没解出来） */
  inst: number;
  /** 召唤物 / 装置 */
  token: boolean;
}

/**
 * 策略 / 指令的**一个变化点**（Rust `RecBandPoint`）。
 *
 * 用户 2026-11-28：「玩家昵称是整局不变的，初始策略也是。但游戏中有道具可以换策略，
 * 还有追随者们策略每回合都会换策略，对局记录中需要体现这一点。」
 * 所以策略不是单个常量：Rust 按回合读、只记**变了**的那几回合，前端写成
 * `阿米娅 → R6 歌利亚`；第一项就是初始策略。
 */
export interface RecBandPoint {
  /** 从第几回合起是这个值（1~15） */
  round: number;
  /** 策略 id（`band_*`）；这一拍没读到就是 null */
  band: string | null;
  /** 当前「指令」（`PlayerSkillStatus.skillId`）；追随者们每回合换的就是它 */
  skill: string | null;
}

/** 一条漏怪明细（`RecEscape`）。 */
export interface RecEscape {
  round: number;
  /** 算在谁头上（玩家序号） */
  owner: number;
  enemy: string;
  /** 召唤物 / 装置 */
  token: boolean;
}

/** 一场联防（`Records.helpBattles` 的元素，ADR-0218）。 */
export interface RecHelpBattle {
  /** 第几回合 */
  round: number;
  /** 这一场联防的漏怪池总数（`enemyCntInTotal`；0 = 没读到） */
  pool: number;
  /** 联防中再次漏掉的只数（`369`） */
  escaped: number;
  /** 实际兜掉的只数，按击杀玩家聚合（`killedByPlayer`） */
  kills: RecHelpKill[];
}

/** 联防里一位玩家实际兜掉的只数。 */
export interface RecHelpKill {
  /** 玩家序号（1~4） */
  player: number;
  count: number;
}

/** 一位玩家的一整局记录（`RecPlayer`）。 */
export interface RecPlayer {
  index: number;
  name: string | null;
  /** 策略（`band_*`） */
  band: string | null;
  hp: number;
  /** 商店等级（`+0x18`，实机确认） */
  shopLv: number;
  chess: RecChess[];
  bonds: RecBond[];
  /** 每回合的布阵 / 盟约（按回合升序） */
  rounds: RecRound[];
  /** **策略 / 指令的变化点**（按回合升序；第一项就是初始策略）。见 `RecBandPoint`。 */
  bands?: RecBandPoint[];
  escaped: RecEscape[];
  /**
   * **自己作战**每回合漏掉的只数 + **明细**（只有本人有）：
   * `337 SelfBattleEnemyEscapeUp` 每漏一只本机发一条（跟有没有进入联防无关），
   * 正文里的 `enemyInstId` 用同一回合「应出」的 `instIdList` 反查成敌人 id。
   * 内存里 `SelfBattleRoundStatus` 这版读不到（恒 0/0/0），所以走抓包。
   */
  selfLeaks?: { round: number; count: number; escapes?: RecSelfEscape[] }[];
  /**
   * 这个人现在**还连着吗**（`connectStateType`；`undefined` = 老存档 / 没读到）。
   *
   * 用户 2026-12-01：「第 9 回合 P2 退了，P4 是一开始就退了」—— 掉线的人在内存里往往
   * 还留着一条（托管继续），卡上要能标出来。
   */
  online?: boolean;
  /** 第一次看到这个人**掉线**的回合（没掉线 = `undefined`）。 */
  offlineAt?: number;
}

/** 一个首领的结算记录（Rust `RecSettleBoss`）：`bossSettleRecords` 的一条 */
export interface MatchSettleBoss {
  /** `boss_4` / `boss_9`（空串 = 名字没读到） */
  bossId: string;
  /** 打死了没有（`isDead`） */
  dead: boolean;
  /** 是不是隐秘核心那个（`isHiddenBoss`） */
  hidden: boolean;
}

/**
 * 本局怎么结束的（Rust `RecSettle`，ADR-0174）。
 *
 * `kind` 是 Rust 在结算那一拍归好的结论（`hideWin` / `hideFail` / `normWin` / `normFail` /
 * `earlyFail` / `unknown`），文案由 `matchHistory.ts::settleTextOf` 统一出。
 */
export interface MatchSettle {
  /** 读到结论的回合（提前阵亡 = 死在哪一回合） */
  round: number;
  /** `settleState`：0 FAILED / 1 SUCCESS（`null` / 缺 = 没读到） */
  state?: number | null;
  bosses: MatchSettleBoss[];
  kind: string;
}

/** **对局记录本**（`Records`）：4 位玩家 + 整局漏怪流水。 */
export interface Records {
  /** 「自己」是 4 人里的哪一个（0 = 还没读到） */
  selfIndex: number;
  /** 本局获得的奖杯（按对局结束状态查表推断，ADR-0206；老存档没有） */
  trophy?: number;
  /** 本局怎么结束的（ADR-0174；老存档 / 中途退出没有） */
  settle?: MatchSettle | null;
  players: RecPlayer[];
  escapes: RecEscape[];
  /**
   * **每回合联防**（Rust `Records.helpBattles`，ADR-0218）：漏怪池 / 联防中再次漏掉 /
   * 每位玩家实际兜掉的只数。老存档没有这一格 → `undefined`，记录页「兜」列显示 —。
   */
  helpBattles?: RecHelpBattle[];
  /**
   * 整局的**悬赏归属**流水（Rust `RecBook.bounties` 攒的，按回合升序）。
   *
   * 谁因悬赏多了什么怪 = 谁选了哪张卡（悬赏卡的载荷里带 `enemyId`，两边一对就是那张卡）。
   * 只覆盖「真的往场上加了怪」的悬赏 —— 纯增益类读不到，别当成「没人选」。
   */
  bounties?: RecBounty[];
  /**
   * 整局的**选卡流水**（Rust `RecBook.picks`，按回合升序）：谁在悬赏档里选了第几张。
   *
   * 与 `bounties`（反推「因悬赏多了什么怪」）互补 —— 这条是**直接读出来的**，
   * 纯增益类悬赏（不加怪）也能记到。
   */
  picks?: RecPick[];
  /**
   * **本机玩家把道具装到干员身上的流水**（Rust `Records.itemUses`，ADR-0225；按回合升序）。
   *
   * 来源是本机上行 `UseEquipUp`（323）：`equipChessInstId` 是道具实例、`charChessInstId`
   * 是目标干员实例。**不是只有消耗型** —— 每次装装备都记；前端按静态数据
   * `trapChesses.trapDuration === 0` 过滤出一次性道具。老存档没有这一格 → `undefined`。
   */
  itemUses?: RecItemUse[];
  /**
   * **商店出现过的每一版整版货物**（Rust `Records.shopRefreshes`，ADR-0232）。
   *
   * 只有新 `(round, refreshSeq)` 记一条：首次看到那一版 `store.goods` 的完整快照；
   * 同一版本的后续状态（买完少一格、冻结、升级）不覆盖。`refreshSeq` 是版本号
   *（特殊商店切换也会变），不是刷新按钮次数。老存档没有这一格 → `undefined`。
   */
  shopRefreshes?: RecShopRefresh[];
  /** **本机玩家的成功买入**（317 + 354 确认，ADR-0232；老存档 `undefined`）。 */
  shopBuys?: RecShopBuy[];
  /** **本机玩家的干员卖出**（325 且 `chessType == CHAR`，ADR-0232；老存档 `undefined`）。 */
  shopSells?: RecShopSell[];
  /**
   * **每回合每人的盟约层数**（Rust `Records.bondLayers`；服务端那份
   * `AutoChessBattlePreparationStatus.bonds`，不是客户端 `GarrisonBond`）。
   *
   * 客户端那份只有人数，层数要读服务端的 `stackCnt`（ADR-0047 §3.3）。`ident` 是**数字**
   * 盟约 id（1..=26），前端用 `autochess_bonds.json` 的 `identifier` 翻成 `yanShip` 这种字符串。
   * 老存档没有这一格 → `undefined`，界面宁可写「层数没读到」，也不拿人数冒充。
   */
  bondLayers?: RecBondLayer[];
  /**
   * **首领回合每名干员对领袖造成的伤害**（Rust `Records.bossDamage`，ADR-0116）。
   *
   * 与游戏领袖战右侧那块「伤害排行」同源；只覆盖 14 / 15 两个首领回合。
   * 百分比用同回合的 `bossHp` 算；老存档没有这一格 → `undefined`，界面不画。
   */
  bossDamage?: RecBossDamage[];
  /** **首领回合的领袖总生命**（`bossDamage` 的百分比分母）。 */
  bossHp?: RecBossHp[];
  /**
   * **首领回合「每棋子实例」的对领袖伤害**（`Records.bossHits`，ADR-0204 §17）。
   *
   * 来源是上行 `341` 的逐击累加，**不截断**、能落到具体棋子；记录页「我方输出」默认就显示它。
   * 老存档没有这一格 → `undefined`，界面回落到 `charOutput`（含小怪的总输出）。
   */
  bossHits?: RecBossHit[];
  /**
   * **首领回合每位玩家对领袖造成的伤害**（`Records.bossPlayers`）。
   *
   * 游戏只保留干员榜单前三，但每位玩家的总伤害另有一格（比例 × 领袖总生命）。
   */
  bossPlayers?: RecBossPlayerDamage[];
  /**
   * **首领回合服务端按玩家统计的对领袖伤害**（`Records.bossServerDamage`，ADR-0223）。
   *
   * 只留档，界面不画（ADR-0223）；老存档没有这一格 → `undefined`。
   */
  bossServerDamage?: RecBossServerDamage[];
  /**
   * **逐事件的伤害聚合**（`Records.damagePairs`，ADR-0116 §6）：所有干员、所有目标。
   *
   * 目标是不是首领由界面按 `bossEnemyMap` 对；老存档没有这一格 → 不画。
   */
  damagePairs?: RecDamagePair[];
  /**
   * **每回合每名干员的总输出**（`Records.charOutput`，ADR-0116 §6）。
   *
   * 来源是客户端 `BattleStats.charAdvancedStats`（它自己算的累计），口径是「打所有敌人」，
   * 所以含小怪、不是「对领袖」。这里是榜单前三之外**所有出过力的干员**。
   */
  charOutput?: RecCharOutput[];
  /**
   * **结算时每位玩家拿到的称号**（Rust `Records.titles`，ADR-0192）。
   *
   * 来源是结算名片 `AutoChessSettleGameTeamViewModel.playerCardList[].titleList` 的
   * `picId`（`comment_icon_1_0`）。中文名 / 维度 / 档位由 `titleCatalog.ts` 翻；
   * 老存档没有这一格 → `undefined`，这一块整段不画。
   */
  titles?: RecTitle[];
}

/** 一位玩家的一条结算称号（`Records.titles` 的元素，ADR-0192）。 */
export interface RecTitle {
  /** 玩家序号（1~4；0 = 名片上的 position 不可信） */
  owner: number;
  /** 玩家 uid（按它对回玩家，比 position 稳） */
  uid: string;
  /** 客户端图标 id（`comment_icon_1_0`） */
  pic: string;
}

/** 一名干员某回合的总输出（`Records.charOutput` 的元素）。 */
export interface RecCharOutput {
  round: number;
  /** 干员（`char_*`） */
  charId: string;
  /** 总输出（含小怪） */
  damage: number;
  /** 单次最高的一击（ADR-0146）；老存档没有这一格 */
  maxHit?: number;
  /** 按伤害类型分桶（ADR-0136）：`0 NONE / 1 物理 / 2 法术 / 3 真实 / 4 治疗 / 5 元素`。 */
  byType?: number[];
  /** 其中来自召唤物 / 装置的伤害（ADR-0203）；老存档没有这一格 */
  summon?: number;
}

/** 一次伤害聚合（`Records.damagePairs` 的元素）。 */
export interface RecDamagePair {
  round: number;
  /** 出手干员（`char_*`） */
  source: string;
  /** 目标（`enemy_*`） */
  target: string;
  damage: number;
}

/** 某个首领回合里一位玩家对领袖造成的伤害（`Records.bossPlayers` 的元素）。 */
export interface RecBossPlayerDamage {
  round: number;
  owner: number;
  /** 占领袖总生命的比例（0~1） */
  ratio: number;
  damage: number;
}

/** 首领回合里一名干员对领袖造成的伤害（`Records.bossDamage` 的元素）。 */
export interface RecBossDamage {
  /** 第几回合（14 最终攻势 / 15 隐秘核心） */
  round: number;
  /** 玩家序号（1~4） */
  owner: number;
  /** 棋子 id（`chessIdentifier`） */
  chess: number;
  /** 对领袖造成的伤害（整回合累计） */
  damage: number;
}

/**
 * 首领回合里「某棋子实例」对领袖造成的伤害（`Records.bossHits`，ADR-0204 §17）。
 *
 * `inst` 与布阵 `chess[].inst` 同一套编号 —— 记录页用它把对领袖伤害落到具体干员。
 */
export interface RecBossHit {
  /** 第几回合 */
  round: number;
  /** 玩家序号（1~4） */
  player: number;
  /** 棋子实例号 */
  inst: number;
  /** 对领袖的累计伤害 */
  damage: number;
  /** 命中次数 */
  hits: number;
  /** 单次最高 */
  maxHit: number;
}

/** 某个首领回合的领袖总生命（`Records.bossHp` 的元素）。 */
export interface RecBossHp {
  round: number;
  hp: number;
  /** 本回合读到的最低剩余比例（0~1；老存档 / 没读到 = `undefined`；留档用，界面不画，ADR-0223） */
  ratio?: number;
}

/** 某个首领回合服务端按玩家统计的对领袖伤害（`Records.bossServerDamage` 的元素，ADR-0223）。 */
export interface RecBossServerDamage {
  round: number;
  /** 玩家序号（1~4） */
  owner: number;
  damage: number;
}

/** 某回合某人的**一条盟约层数**（`Records.bondLayers` 的元素） */
export interface RecBondLayer {
  round: number;
  /** 玩家序号（1~4） */
  owner: number;
  /** 服务端 `bondIdentifier`（1..=26；查 `autochess_bonds.json` 的 `identifier`） */
  ident: number;
  /** **持久层数**（`stackCnt`；整局只增不减） */
  layer: number;
  /** 本场临时层（`stackTmpCnt`；备战期 0） */
  tmp: number;
  /** 在场人数（`charCnt`） */
  chars: number;
  /** 服务端 `isActive` */
  active: boolean;
}

/** 一条悬赏归属（`Records.bounties` 的元素） */
export interface RecBounty {
  round: number;
  /** 归属玩家序号（1~4） */
  owner: number;
  enemyId: string;
  count: number;
}

/** 一条**选卡**（`Records.picks` 的元素）：某人在某个悬赏档里选了哪张 */
export interface RecPick {
  round: number;
  /** 玩家序号（1~4） */
  owner: number;
  /** 选中的卡 id（与 `autochess_bounties.json` 的 `key` 同源） */
  unitId: string;
  /** 那张卡的槽位号 */
  slot: number;
}

/** 一条**本机装备使用**（`Records.itemUses` 的元素，ADR-0225）：上行 `UseEquipUp`（323）的原值解析。 */
export interface RecItemUse {
  /** 使用时的回合（1~15） */
  round: number;
  /** 道具棋子 id（`chess_item_*`；是不是消耗型由静态数据判） */
  item: string;
  /** 目标干员棋子 id（`chess_char_*`；没解析到 = 空串） */
  target: string;
  /** 道具实例 id（0 = 没读到） */
  itemInst?: number;
  /** 目标干员实例 id（0 = 没读到） */
  targetInst?: number;
  /** 使用前客户端金币（`RunTimeScenePlayerData.shopCoin`；没读到 / 同拍多条不分摊 → `null` / 缺省） */
  coinBefore?: number | null;
  /** 使用后客户端金币（第一次观察到变化时的值；没确认 → `null` / 缺省） */
  coinAfter?: number | null;
}

/** 商店一个货位的原值（`Records.shopRefreshes[].goods[]`，ADR-0232）。 */
export interface RecShopGood {
  /** 货位（`slotId`，0 起） */
  slot: number;
  /** 数字 `chessIdentifier`（干员 0..311 / 道具 312..427；前端按 `identifier` 查名字） */
  chess: number;
  price: number;
  frozen: boolean;
}

/** 商店的一版（`round + refreshSeq`；`Records.shopRefreshes` 的元素，ADR-0232）。 */
export interface RecShopRefresh {
  round: number;
  /** `StoreInfo.refreshSeq` */
  seq: number;
  level: number;
  coin: number;
  upgradePrice: number;
  refreshPrice: number;
  /** 协议 `isSpecialGoods` 的枚举原值（`AutoChessBattleShopGoodsType`） */
  goodsType: number;
  freeRefreshCnt: number;
  specialRefresh: boolean;
  goods: RecShopGood[];
}

/** 一次**成功**的本机买入（`Records.shopBuys` 的元素，ADR-0232）。 */
export interface RecShopBuy {
  round: number;
  /** 下单时那一版商店的 `refreshSeq` */
  seq: number;
  slot: number;
  isSpecial: boolean;
  /** 被买走的棋子（数字 `chessIdentifier`） */
  chess: number;
  /** 标价（下单那一版 `goods[].price`） */
  price: number;
}

/** 一次本机**卖出干员**（`Records.shopSells` 的元素，ADR-0232）。 */
export interface RecShopSell {
  round: number;
  seq: number;
  /** 棋子实例 id */
  inst: number;
  /** 干员的数字 `chessIdentifier` */
  chess: number;
  /** 服务端 `charChess[].soldPrice` */
  price: number;
}

/**
 * 对局阶段（`AutoChessGameStateType` 的 15 个取值）。
 *
 * 为什么文案不用枚举名：这行要贴在游戏旁边，玩家看的是「备战 / 作战 / 结算」，
 * 不是 `BATTLE_WAITING`。枚举名只留在文档与 `verify_hud` 里。
 */
export const PHASE_LABELS: Record<number, string> = {
  0: "未开始",
  1: "载入中",
  2: "特训备战",
  3: "备战",
  4: "作战",
  5: "联防作战",
  6: "首领战",
  7: "结算",
  8: "结束",
  9: "暂停",
  100: "等待作战",
  101: "等待首领备战",
  102: "备战重开",
  103: "特训备战重开",
  104: "首领战重开",
};

/**
 * **准备阶段** = **对局开始之前**那一段（用户 2026-11-25 更正）。
 *
 * 用户原话：「“准备阶段”实际指的是找到对局，确认对局信息，玩家选择策略这一段，
 * 之后进入实际对局后的阶段就用原来的名称。」所以：
 *
 * - `0 未开始` / `1 载入中`（对局还没建起来）→ **准备阶段**；
 * - 进了对局（`2 特训备战` / `3 备战` / `100~103` 那几档 waiting·restart）→ **游戏原名**，
 *   不再并成「准备阶段」；
 * - `4/5/6/104` 作战 / 联防作战 / 首领战（+重开）、`7` 结算、`8` 结束，本来就用原名。
 *
 * 早先那版把 0/1/2/3/100~103 全算准备阶段 —— 那是**错的**（`3 备战` 已经是进了对局的备战期），
 * 别再改回去。没有战场状态但有本局身份（`scene`）的那种「还没进对局」也写准备阶段，
 * 见 `phaseLabelOfLive`。
 */
const PREMATCH_STATES: ReadonlySet<number> = new Set([0, 1]);

/** 阶段 → 人话（准备阶段 / 游戏原名；认不出的取值原样标出来，不猜）。 */
export function phaseLabelOf(state: number | null | undefined): string {
  if (state === null || state === undefined) return "—";
  if (PREMATCH_STATES.has(state)) return "准备阶段";
  return PHASE_LABELS[state] ?? `阶段${state}`;
}

/**
 * 整份快照的阶段文案：有战场状态就按它的 `state`，没有但**已经有本局身份**（`scene`
 * 读到了 = 匹配成功 / 确认本局信息 / 选策略那一屏）就写「准备阶段」，两样都没有 = 「—」。
 *
 * 这一条是用户 2026-11-25 那个更正的另一半：准备阶段不靠枚举值猜，靠「对局有没有开始」判。
 */
export function phaseLabelOfLive(live: LiveRounds | null): string {
  const st = live?.status;
  if (st) return phaseLabelOf(st.state);
  if (live?.scene) return "准备阶段";
  return "—";
}

/** 悬停里用的「精确档位」（枚举原值的人话，不做归并） */
export function phaseDetailOf(state: number | null | undefined): string {
  if (state === null || state === undefined) return "—";
  return PHASE_LABELS[state] ?? `阶段${state}`;
}

/** 阶段归类：作战中 / 准备中 / 其它（决定这一行用什么颜色）。 */
export function phaseKindOf(state: number): "battle" | "prepare" | "other" {
  if (state === 4 || state === 5 || state === 6 || state === 104) return "battle";
  if (
    state === 0 ||
    state === 1 ||
    state === 2 ||
    state === 3 ||
    state === 100 ||
    state === 101 ||
    state === 102 ||
    state === 103
  ) {
    return "prepare";
  }
  return "other";
}

/** 倒计时（秒）：`forceEnd` 是 Unix 秒，减当前时间；没给 → null。 */
export function countdownOf(
  status: LiveStatus | null | undefined,
  nowMs: number,
): number | null {
  if (!status || !status.forceEnd) return null;
  return Math.max(0, Math.round(status.forceEnd - nowMs / 1000));
}

/** `m:ss`（超过一小时给 `h:mm:ss`）。 */
export function fmtCountdown(sec: number): string {
  if (!Number.isFinite(sec) || sec < 0) return "—";
  const s = Math.round(sec);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const ss = s % 60;
  const pad = (n: number) => String(n).padStart(2, "0");
  return h > 0 ? `${h}:${pad(m)}:${pad(ss)}` : `${m}:${pad(ss)}`;
}

/** 状态行要画的几段（纯函数，`verify_hud` 直接对拍）。 */
export interface LiveStatusView {
  /** 「第 14 回合 · 备战 · 剩余 0:42」 */
  head: string;
  /** 「9 / 11 / 17 / 21」（服务端给了玩家才有） */
  players: string;
  /** 「自战 8/12 · 漏 1」（自战这一回合的已杀 / 应出 + 自战漏怪）；没数据就是空串（ADR-0048） */
  self: string;
  /** 「漏 2 只」（**联防**那份）；没漏就是空串 */
  leaks: string;
  /** 整行 */
  text: string;
  kind: "battle" | "prepare" | "other";
  /** 悬停：枚举原值、截止时刻、玩家明细都写全（屏幕上放不下） */
  hint: string;
}

/**
 * 把战场状态变成「一行字」。
 *
 * 三段的取舍：**阶段与倒计时第一优先**（决定「现在该干什么」），玩家血量第二（同盟要盯队友），
 * 漏怪只在真的漏了才占位置 —— 336px 宽的看板不该常驻一个「漏 0 只」。
 */
export function statusViewOf(live: LiveRounds | null, nowMs: number): LiveStatusView | null {
  const st = live?.status;
  if (!st) return null;
  const phase = phaseLabelOf(st.state);
  const cd = countdownOf(st, nowMs);
  const head =
    cd === null
      ? `第 ${st.round} 回合 · ${phase}`
      : `第 ${st.round} 回合 · ${phase} · ${cd === 0 ? "0:00" : `剩余 ${fmtCountdown(cd)}`}`;
  const players = st.players.length ? st.players.map((p) => String(p.hp)).join(" / ") : "";
  // 自战（ADR-0048）：应出 / 已杀 / 已漏都在，`selfTotal = 0` 表示这一拍没自战（或还没读到）
  const selfSeg =
    st.selfTotal > 0
      ? `自战 ${st.selfKilled}/${st.selfTotal}${st.selfEscaped > 0 ? ` · 漏 ${st.selfEscaped}` : ""}`
      : "";
  const leaks = st.escaped > 0 ? `漏 ${st.escaped} 只` : "";
  // 击杀（ADR-0130）：`enemyStats` 里 HP_ZERO 的计数之和；`enemyEscaped` 是同一张表的漏怪数，
  // 与上面那个 `leaks`（联防明细条数）不是一路，所以分开写。
  const killSeg = (st.kills ?? 0) > 0 ? `击杀 ${st.kills}` : "";
  const text = [head, players ? `生命 ${players}` : "", selfSeg, killSeg, leaks]
    .filter(Boolean)
    .join(" · ");
  const hint = [
    `阶段 ${st.state}（${phaseDetailOf(st.state)}）· 第 ${st.round} 回合`,
    st.forceEnd ? `截止 ${new Date(st.forceEnd * 1000).toLocaleTimeString()}` : "",
    st.players.length
      ? st.players
          .map(
            (p) =>
              `玩家 ${p.uid}：生命 ${p.hp}、商店 ${p.shopLv}${p.finish ? "、已出局" : ""}${
                p.connect ? "" : "、掉线"
              }`,
          )
          .join("；")
      : "",
    st.selfTotal > 0
      ? `自战：应出 ${st.selfTotal} / 已杀 ${st.selfKilled} / 已漏 ${st.selfEscaped}`
      : "",
    (st.kills ?? 0) > 0 || (st.enemyEscaped ?? 0) > 0
      ? `本回合击杀 ${st.kills ?? 0} · 漏怪 ${st.enemyEscaped ?? 0}${
          (st.enemyEncountered ?? 0) > 0 ? ` · 遭遇 ${st.enemyEncountered}` : ""
        }`
      : "",
    st.escaped > 0 ? `联防漏怪 ${st.escaped} 只` : "",
    `读自 ${st.addr}`,
  ]
    .filter(Boolean)
    .join("\n");
  return { head, players, self: selfSeg, leaks, text, kind: phaseKindOf(st.state), hint };
}

/** 这一局现在是第几回合（没有战场状态 → null）。 */
export function liveRoundOf(live: LiveRounds | null): number | null {
  const r = live?.status?.round;
  return r && r >= HUD_FIRST_ROUND && r <= HUD_LAST_BOSS_ROUND ? r : null;
}

/**
 * `enemyType` 的下标序（**1 起**）：`specialEnemyRandomTypeDict` 的 key 序。
 *
 * 为什么不能写死成常量：这张表是**数据**，赛季换了类型 / 顺序可能跟着变；拿不到数据时
 * 返回空数组，调用方就当作「这一局认不出类型」，而不是按旧常量瞎猜。
 */
export function typeOrder(file: AutochessEnemiesFile | null | undefined): string[] {
  return Object.keys(file?.specialEnemyRandomTypeDict ?? {});
}

/** 下标（1 起）→ 类型名；越界 / 没数据 → `null`。 */
export function typeOfIndex(
  file: AutochessEnemiesFile | null | undefined,
  index: number,
): string | null {
  if (!Number.isInteger(index) || index < 1) return null;
  return typeOrder(file)[index - 1] ?? null;
}

/** 类型名 → 下标（1 起）；未知 → 0。 */
export function indexOfType(
  file: AutochessEnemiesFile | null | undefined,
  type: string,
): number {
  const at = typeOrder(file).indexOf(type);
  return at < 0 ? 0 : at + 1;
}

/** 某一回合的原始记录（没这一回合 → 空数组）。 */
export function roundEntries(live: LiveRounds | null, round: number): LiveRoundEntry[] {
  return live?.rounds?.[String(round)] ?? [];
}

/** 有数据的回合号（升序）。 */
export function liveRounds(live: LiveRounds | null): number[] {
  return Object.keys(live?.rounds ?? {})
    .map(Number)
    .filter((r) => Number.isInteger(r) && r >= HUD_FIRST_ROUND && r <= HUD_LAST_BOSS_ROUND)
    .sort((a, b) => a - b);
}

/**
 * 这一回合属于哪一类。
 *
 * 判据：把这一回合所有记录的 `type` 按**累计只数**投票，取最多的那一类；
 * **`SPECIAL` 不参与投票** —— 特异会「串场」到别的回合里（2026-11-23 两份实机快照都有
 * 「TIMES 回合里混一条 SPECIAL」的情况），拿它投票会把整张表投错。
 * 整回合只有 `SPECIAL` 时才是特异（本季正好 6 个回合）。
 *
 * 并列时按数据里的类型顺序取靠前的那个 —— 保证同一个输入永远给同一个结果（可对拍）。
 */
export function roundTypeOf(
  file: AutochessEnemiesFile | null | undefined,
  entries: readonly LiveRoundEntry[],
): string | null {
  const tally = new Map<string, number>();
  for (const e of entries) {
    const t = typeOfIndex(file, e.type);
    if (!t) continue;
    tally.set(t, (tally.get(t) ?? 0) + Math.max(0, e.count));
  }
  if (!tally.size) return null;
  const voted = [...tally.entries()].filter(([t]) => t !== SPECIAL_ENEMY_TYPE);
  const pool = voted.length ? voted : [...tally.entries()];
  const order = typeOrder(file);
  pool.sort((a, b) => {
    if (b[1] !== a[1]) return b[1] - a[1];
    return order.indexOf(a[0]) - order.indexOf(b[0]);
  });
  return pool[0]?.[0] ?? null;
}

/** 回合 → 类型（1–15；认不出的回合不出现）。HUD 拿它填「回合计数」表里还没手记的格子。 */
export function autoMarksOf(
  file: AutochessEnemiesFile | null | undefined,
  live: LiveRounds | null,
): Record<number, string> {
  const out: Record<number, string> = {};
  for (const round of liveRounds(live)) {
    const t = roundTypeOf(file, roundEntries(live, round));
    if (t) out[round] = t;
  }
  return out;
}

/**
 * 本局抽中的那几类特训（按数据顺序）。
 *
 * **正好 3 类才返回**（`PICKED_ENEMY_TYPES`）：这是「本局抽 3 类」的规则，凑不齐说明这一局
 * 的表还没建全 / 数据对不上 —— 这时候宁可不动记录板上已经选好的 3 类（与 ADR-0038 的
 * 「3 类齐全才换」同一条口径）。
 */
export function pickedTypesOf(
  file: AutochessEnemiesFile | null | undefined,
  live: LiveRounds | null,
): string[] {
  const seen = new Set<string>();
  for (const round of liveRounds(live)) {
    const t = roundTypeOf(file, roundEntries(live, round));
    if (t && t !== SPECIAL_ENEMY_TYPE) seen.add(t);
  }
  const order = typeOrder(file);
  const picked = [...seen].sort((a, b) => order.indexOf(a) - order.indexOf(b));
  return picked.length === PICKED_ENEMY_TYPES ? picked : [];
}

/**
 * 这一局排期的**指纹**：15 个回合各是哪一类，按回合号拼成 `1:TIMES|2:ELEMENT|…`。
 *
 * 用途只有一个：判断「是不是换了一局」（记录板据此清掉上一局的手记，见 `HudRun.battleSig`）。
 * 刻意**只看类型、不看具体敌人** —— 类型分布在一局内是固定的（出怪表建好就不再变），
 * 而具体敌人列表可能随着数据补全而抖一下；拿敌人列表当指纹会在同一局里误判「换局」。
 *
 * **15 个回合全认出来才给**：少了任何一个都不能断言「这是新的一局」，
 * 否则刚进局、表还没建全的那几拍会把用户的手记清掉。
 */
export function battleSignatureOf(
  file: AutochessEnemiesFile | null | undefined,
  live: LiveRounds | null,
): string | null {
  const marks = autoMarksOf(file, live);
  const parts: string[] = [];
  for (let r = HUD_FIRST_ROUND; r <= HUD_LAST_BOSS_ROUND; r++) {
    const t = marks[r];
    if (!t) return null;
    parts.push(`${r}:${t}`);
  }
  return parts.join("|");
}

/** 一批原始出怪行按 key 合并只数（多的一路在前）。 */
export function compositionOfEntries(
  rows: readonly LiveRoundEntry[] | null | undefined,
): { key: string; count: number }[] {
  const agg = new Map<string, number>();
  for (const e of rows ?? []) {
    agg.set(e.key, (agg.get(e.key) ?? 0) + Math.max(0, e.count));
  }
  return [...agg.entries()]
    .map(([key, count]) => ({ key, count }))
    .filter((it) => it.count > 0)
    .sort((a, b) => b.count - a.count || a.key.localeCompare(b.key));
}

/** 本回合实际出到的敌人（按 key 合并只数；多的一路在前）。 */
export function compositionOf(live: LiveRounds | null, round: number): { key: string; count: number }[] {
  return compositionOfEntries(roundEntries(live, round));
}

/** 本回合每个敌人的**实际只数**（`key → 只数`；不在表里 = 本回合不出它）。 */
export function countsOfRound(live: LiveRounds | null, round: number): Record<string, number> {
  const out: Record<string, number> = {};
  for (const it of compositionOf(live, round)) out[it.key] = it.count;
  return out;
}

/**
 * 「自战应出」= 这一回合要出几只怪。
 *
 * **两个口径，内存优先**（ADR-0048 §9）：
 *   ① `src === "memory"`：`live.bounty.total` —— 服务端 `selfBattleInfo.enemyInfos` 里
 *      这一回合的怪逐条数出来，**已经把排期和悬赏合并好了**（R9 的小 boss、R11 加不加都在里面）。
 *      这是游戏自己认的数，不用猜。
 *   ② `src === "table"`（读不到时兜底）：**排期表里本回合所有行的只数之和 + 悬赏档**。
 *      档位表是用户口述的玩法规律（R3/R4/R9 +1、R11 +0~+1），所以只能给**区间**：11~12。
 *
 * 用户 2026-11-25 的原话：「应出 查出怪表就能算，R3/4/9/11 再加上可能有的悬赏怪」，
 * 后来改口径：「悬赏信息内存里读得到吗」→ 读得到，所以以内存为准。
 */
export function expectedOfRound(
  live: LiveRounds | null,
  round: number,
  extra: { min: number; max: number } = { min: 0, max: 0 },
): {
  schedule: number;
  /** 内存里这一回合的实际只数（读不到 = null，不是 0） */
  memTotal: number | null;
  bountyMin: number;
  bountyMax: number;
  totalMin: number;
  totalMax: number;
  src: "memory" | "table";
} {
  const schedule = compositionOf(live, round).reduce((n, e) => n + e.count, 0);
  const mem = live?.bounty?.total ?? 0;
  const min = Math.max(0, Math.trunc(extra.min));
  const max = Math.max(min, Math.trunc(extra.max));
  if (mem > 0) {
    return {
      schedule,
      memTotal: mem,
      bountyMin: 0,
      bountyMax: 0,
      totalMin: mem,
      totalMax: mem,
      src: "memory",
    };
  }
  return {
    schedule,
    memTotal: null,
    bountyMin: min,
    bountyMax: max,
    totalMin: schedule + min,
    totalMax: schedule + max,
    src: "table",
  };
}


/** 这一局整个排期里一共有几条记录（判「表建好了没有」用）。 */
export function entryCountOf(live: LiveRounds | null): number {
  return Object.values(live?.rounds ?? {}).reduce((n, rows) => n + rows.length, 0);
}

/** 认出了几个回合。 */
export function roundsKnown(live: LiveRounds | null): number {
  return liveRounds(live).length;
}

/**
 * 记录板头部那枚**扫描状态标**要说什么（ADR-0060；按钮时代的口径是 ADR-0052）。
 *
 * `text` 是标上**能放下**的几个字；`hint` 是悬停里的完整解释（为什么没数据 / 下一步做什么）。
 * 提权状态单独给一条：没提权时一切看起来都「在跑」，但永远读不到 —— 那是最容易被误当成
 * 「这功能坏了」的一种。
 */
export interface LiveChipStatus {
  text: string;
  /** `live` = 有数据；`busy` = 正在扫；`warn` = 能跑但缺前提；`idle` = 没在跑；`error` = 读不了 */
  cls: "live" | "busy" | "warn" | "idle" | "error";
  hint: string;
}

/**
 * 记录板头部那枚**状态标**（ADR-0060，**不再是按钮**）。
 *
 * 用户 2026-11-27：「我想将启动内存扫描的按钮去了，hud打开后，抓到新对局的300包后，自动开启
 * 内存扫描，对局结束后，自动关闭。」—— 开关动作已经交给 `netsniff::spawn_auto`（Rust 一条
 * 编排线程），这里只回答「现在在干什么」，没有一个可点的东西。
 *
 * 文案都很短（chip 里放得下），颜色负责区分状态：
 *   · **等待进局** —— 没在对局里（还没抓到 `300`，或上一局刚结束）
 *   · **扫描中** —— 正在扫游戏堆 / 每 0.5 s 点读
 *   · **已连上** —— 准备阶段：本局配置读到了，出怪排期还要等进作战
 *   · **已就绪** —— 本局排期已经在内存里
 *   · **未提权** / **读不了** —— 自动开扫的前提没满足（这一局的内存数据会是空的，抓包那份照样有）
 *
 * 早先那版的「启动 / 扫描中」两个文案是**按钮**语义（文字回答「点它是开还是关」），
 * 按钮没了之后就不成立了 —— 别再改回去。
 */
export function liveStatusOf(live: LiveRounds | null, elevated: boolean): LiveChipStatus {
  if (!live) {
    return {
      text: "等待进局",
      cls: "idle",
      hint: "抓到本局 300 包会自动开始读游戏内存（进局那一刻服务端才发）；对局结束后自动停",
    };
  }
  if (live.phase === "build") {
    // 版本闸（ADR-0183）：指纹明确不一致 → Rust 根本没起扫描线程。
    // 这里**说事实、不给操作**（ADR-0063）：数据是「没读」，不是「读不出来」。
    return {
      text: "版本不符",
      cls: "warn",
      hint:
        (live.error ?? "本机客户端不是本版 HUD 对应的那一版") +
        " —— 内存数据不读（读错比读不到更糟）；抓包那份（首领 / 战场 / 禁用盟约 / 4 人名单）照样有",
    };
  }
  if (live.phase === "error") {
    return {
      text: "读不了",
      cls: "error",
      hint:
        (live.error ?? "读不了游戏进程（需要管理员权限）") +
        " —— 这一局的内存数据会是空的；抓包那份（首领 / 战场 / 禁用盟约 / 4 人名单）照样有",
    };
  }
  if (!live.running) {
    if (live.phase === "done") {
      return {
        text: "等待进局",
        cls: "idle",
        hint: live.note ?? "本局已结算、对局记录已保存，扫描已自动停止；下一局抓到 300 会自动重开",
      };
    }
    if (!elevated) {
      // 正常启动走不到这一档（清单是 requireAdministrator、启动闸在 main.rs，ADR-0182）；
      // 留着只为「引擎读数与本进程状态对不上」时能说清原因，不再指任何设置项。
      return {
        text: "未提权",
        cls: "warn",
        hint:
          "本进程没有管理员权限（正常启动不会出现，重启程序会再走一次 UAC）。" +
          "没提权时抓包那一份（首领 / 战场 / 禁用盟约 / 4 人名单）照样有",
      };
    }
    return {
      text: "等待进局",
      cls: "idle",
      hint: live.note ?? "抓到本局 300 包会自动开始读游戏内存；对局结束后自动停",
    };
  }
  // ---- 以下都在跑 ----
  const known = roundsKnown(live);
  if (live.phase === "scanning") {
    return {
      text: "扫描中",
      cls: "busy",
      hint: live.note ?? "正在扫游戏堆里的出怪表（约 3~7 s）",
    };
  }
  if (known > 0) {
    return {
      text: "已就绪",
      cls: "live",
      hint:
        `已从游戏内存读出本局 ${known} 个回合的排期（扫一次 ${live.scannedMs} ms；` +
        `之后每 0.5 s 点读）。到结算、对局记录落盘后会自动停`,
    };
  }
  if (live.scene) {
    return {
      text: "已连上",
      cls: "live",
      // 悬停里**不写**「禁用盟约 N 条 / 首领 X」（用户 2026-11-24 明确）—— 只说还在等什么
      hint:
        `准备阶段（对局还没开始）/ 刚进对局：本局配置已从内存读到；出怪排期进对局后自动读` +
        `（扫一次 ${live.scannedMs} ms，之后每 0.5 s 点读）`,
    };
  }
  return {
    text: "扫描中",
    cls: elevated ? "live" : "warn",
    hint: live.note ?? "已开扫：正在等本局的数据（进对局 / 进作战后自动读）",
  };
}
