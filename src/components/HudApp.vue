<script setup lang="ts">
/**
 * 卫戍协议 HUD：**两个合并窗的看板**（`docs/adr/0091`，取代 0039 的浮窗那一套）。
 *
 * 同一个组件按窗口 label 分成两组画（台账在 `src/hudSections.ts`）：
 *   · **实况窗** `hud` —— 游戏状态（难度 / 回合 / 阶段 / 倒计时 + 计数行 + 本回合出怪）、
 *     盟约（可用 / 禁用两档）、悬赏（本回合额外怪 + 6 张候选）。固定 320 宽、高度跟内容、
 *     **整窗透明**（ADR-0094 起不再点击穿透：块头、两档切换、卡片都能点）；
 *   · **信息窗** `hud-info` —— 敌人图鉴、棋子图鉴、对局记录、内存转储。普通置顶窗、
 *     用户自由缩放、不穿透，自检 / 穿透开关 / ✕ 都长在它的标题栏上。
 *
 * 详情卡：点开一个敌人，卡下方画**它自己**的入场路线 —— 只有飞行敌人画（地面沿地形走到门），
 * 一条路线一行、一行一个显隐开关；首领那枚画它自己的 spawn 行（一步不走就画一枚点）。
 *
 * 数据来源（2026-11-28 起 **HUD 里不再有 OCR**）：
 *   · **抓包**（ADR-0059 / ADR-0061）：`300` 给本局首领 / 隐秘核心 / 3 类特训 / 10 条禁用盟约 /
 *     战场 / 每人禁用干员，`302.specialPreparation` 给机变那一屏的 6 张悬赏候选（+ `332` 增量
 *     给「谁选了第几张」）。明文 TCP 6101，不需要提权读内存，也不需要抓帧。
 *   · **内存**（ADR-0042 / 0043 / 0057）：15 个回合的出怪排期、阶段 / 回合 / 倒计时、
 *     本回合因悬赏额外加来的怪。抓包没给到的才退回它。
 * 于是这块板**没有设置态**（ADR-0037 §14）：3 类 / 首领 / 禁用盟约 / 战场全由上面两条路写进
 * `HudRun`，HUD 里没有任何手填入口。
 *
 * 数据只用现成的静态 JSON：关卡（`autochess_levels`）、特训类型（`autochess_enemies`）、
 * 盟约（`autochess_bonds`）、敌名（`enemies`）。裁决都在 `src/hudModel.ts`。
 */
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import { listen, currentWindowLabel, isObsRuntime, type UnlistenFn } from "../runtime";
import { api } from "../api";
import { ACT3_STAGE_CALIBRATIONS } from "../stageCalibrations";
import type { RouteOverlayMarker, RouteOverlayPayload, RouteOverlayStroke } from "../api";
import type { PrepBondEntry, PrepBondProbe } from "../api";
import type { HudState, ObsStatus } from "../api";
import { battleText, createOutputProjection, recSecs, type DmgTipData } from "../hudOutput";
import { createChessResolver, type ChessResolver } from "../chessIdentity";
import { dataApi } from "@kit/data";
import { config, initConfig, saveConfig } from "../configStore";
import {
  LIVE_APPEARANCE_DEFAULT,
  LIVE_BOND_GAP_MAX,
  LIVE_BOND_GAP_MIN,
  LIVE_CARD_STYLES,
  LIVE_FONT_COLOR_FALLBACK,
  LIVE_FONT_SCALE_MAX,
  LIVE_FONT_SCALE_MIN,
  LIVE_FONT_TIERS,
  liveAppearanceCssVars,
  normalizeLiveAppearance,
  type LiveAppearance,
  type LiveCardStyle,
  type LiveFontTier,
} from "../liveAppearance";
import {
  DEFAULT_POWER_FACTORS,
  DEFAULT_REPLACED_COUNT_RANGE,
  modeLabelOf,
  bountyHostRoute,
  bountyLastRound,
  buildMapModel,
  enemyEffectivePower,
  findGroundPath,
  hasFlyingBounty,
  isBountyRound,
  bountyExtraOfRound,
  levelForRound,
  predictedRoundCount,
  resolveRouteByIndex,
  routeLegs,
  stageShortId,
  tileColor,
  waveRoleOf,
  type MapLevel,
  type MapModel,
  type NormalizedRoute,
  type PowerFactors,
  type SlotKind,
  type WaveMotion,
} from "@kit/mapModel";
import { compactStat, dataScaleOf, enemyScaleOf, fmtMul, scaledStats, scaleSourceLabel } from "../autochessScale";
import {
  OVERRIDE_BADGE,
  enemyOverrideOf,
  overrideSourceText,
  overrideTipText,
  type EnemyOverride,
} from "../enemyOverrides";
import {
  autoMarksOf,
  battleSignatureOf,
  battlefieldOfStageId,
  compositionOf,
  compositionOfEntries,
  liveRoundOf,
  liveStatusOf,
  pickedTypesOf,
  statusViewOf,
  type LiveRounds,
  type NetState,
} from "../liveRounds";
import {
  cardKindsOf,
  enemyStatAnomalyOf,
  roundCardsOf,
  statusHeadOf,
  type EnemyStatPredicted,
  type StatusCard,
} from "../hudStatus";
import { dumpOf, type PhaseKey, type PhaseSource } from "../hudDebug";
import {
  picksOfOwner,
  chessKindLabel,
  collapsedOf,
  bandAtRoundOf,
  bandTrailOf,
  coverCellText,
  fieldGroupsOf,
  leakCellText,
  playerViewsOf,
  recordsOf,
  recordsSummaryOf,
  selfIndexOf,
  type RecBandView,
  type RecChessView,
  type RecBondView,
  type RecLook,
  type RecPickView,
  type RecPickReward,
  type RecPlayerView,
  type RecRoundView,
} from "../hudRecords";
import { bountyEntriesOf, bountyRoundsText } from "../bountyModel";
import {
  bondGlyphTransform,
  bondGroupIconKey,
  hasHudIcon,
  loadBondGlyphs,
  loadHudIcons,
} from "../autochessUiIcons";
import { compareEnemyIndex } from "@kit/utils";
import {
  groupOfLabel,
  LIVE_CARDS,
  LIVE_WIDTH_DEFAULT,
  LIVE_WIDTH_MAX,
  LIVE_WIDTH_MIN,
  showsIn,
  type HudComponentId,
  type HudWindowGroup,
  type LiveCardId,
} from "../hudSections";
import { applyHomography, solveHomography, type Pt } from "@kit/homography";
import { modelHomographyDetailed, type ProjectedBoard } from "../cameraProjection";
// 敌人的「攻击性」（攻击方式 + 伤害类型，远程带攻击半径）：出怪卡上替换掉原来的战力（ADR-0170）
import { attackStyleOf, baseLevel } from "@kit/enemyModel";
import EnemyAvatar from "@kit/components/EnemyAvatar.vue";
import HudIcon from "./HudIcon.vue";
// 敌情卡（图鉴口径）：从 actool 的 `EnemySheet` 搬来，去掉登场 / 模型两块（ADR-0088）
import EnemySheet from "./EnemySheet.vue";
// 棋子图鉴（ADR-0089）：参考 actool 的「棋子」页，按干员一格、点开看这一枚的模式内数据。
// `groupChess` 是纯内核：外壳用它算「N 名干员」这个计数，与网格里的分组合计同源。
import ChessDex from "./ChessDex.vue";
import { filterChessRows, groupChess } from "../chessDex";
import { bondEffectText, bondGroupOf, bondsInDisplayOrder } from "@kit/bondModel";
// 结算称号表（18 个 = 6 维度 × 3 档，ADR-0192）：内存只给 `comment_icon_1_0`，中文名在这里翻。
import { titleById, titleByPic, titleTypeLabel } from "../titleCatalog";
// 自检胶囊挂在**信息窗**标题栏里（用户 2026-11-29：「把自检挪到标题栏里去，别在界面上挡信息」）。
// 以前它是 main.ts 里单独 `createApp` 的一颗 fixed 胶囊，压在最左下角、会盖住最后一行。
import HudSelfCheck from "./HudSelfCheck.vue";
import HistoryList from "./HistoryList.vue";
import BossGlyph from "./BossGlyph.vue";
import TrophyBadge from "./TrophyBadge.vue";
import {
  durationOf,
  matchSourceOf,
  settleFailed,
  settleTextOf,
  stampOf,
  type MatchFile,
  type MatchSummary,
} from "../matchHistory";
import type { GarrisonInfo, HotkeySpec, RichTextData } from "../types";
import { OBS_PORT_DEFAULT, OBS_PORT_MAX, OBS_PORT_MIN } from "../types";
import type {
  AutochessBountiesFile,
  AutochessChoiceEffectsFile,
  AutochessEnemiesFile,
  AutochessStageImagesFile,
  AutochessStageSignaturesFile,
  BandEffectsFile,
  BandsFile,
  Bond,
  ChessesFile,
  EnemiesFile,
  EnemyDetail,
  EnemyMotionEntry,
  GarrisonsFile,
  OperatorRosterFile,
  RoutePoint,
} from "@kit/dataTypes";
import {
  PICKED_ENEMY_TYPES,
  SPECIAL_ENEMY_TYPE,
  bannedBonds,
  clampRound,
  counterTypes,
  emptyHudRun,
  enemyTypeOptions,
  isBossRound,
  HIDDEN_BOSS_LABEL,
  isHiddenBoss,
  normalizeHudRun,
  needsRouteMap,
  routeIndicesOfSlot,
  rosterOf,
  battlefieldOf,
  stageFieldOfRound,
  slotMeaningOf,
  specialOption,
  usableBonds,
  type EnemyTypeOption,
  type HudRun,
  type RosterCell,
  type RosterRow,
} from "../hudModel";

/** 缩略图格子边（地图页是 24；HUD 要更小，5×9 也跟着缩小） */
const CELL = 16;
/** 与地图页同一个默认模式（同盟·终极 = `终极模拟`）—— HUD 不做模式选择 */
/**
 * **兜底**模式：内存还没读到 `SceneGameData.modeId` 时才用它（进对局前 / 读不到）。
 *
 * 用户 2026-11-25：「既然能读到那游戏状态那里就用改数据更新啊」—— 之前整块都按这个常量算
 * （模式名 / 关卡 / 加成 / 首领血量），换个模式就是替游戏说假话。现在一律走 `modeId`（内存优先）。
 */
const FALLBACK_MODE_ID = "mode_multi_abyss";

const model = ref<MapModel | null>(null);
const acEnemies = ref<AutochessEnemiesFile | null>(null);
const bonds = ref<Bond[]>([]);
const enemyFile = ref<EnemiesFile | null>(null);
/** 特训随机池成员的「地面 / 飞行」机动（`×N` 要按机动匹配槽位） */
const motions = ref<Record<string, EnemyMotionEntry>>({});
/** 实机战场图清单（每张战场 3 个场地，910×512；见 `docs/adr/0037` §6c） */
const stages = ref<AutochessStageImagesFile | null>(null);
/** 判「本局是哪张战场」用的 32×18 灰度签名（每张战场的常规场地，见 ADR-0038） */
const stageSigs = ref<AutochessStageSignaturesFile | null>(null);
/** 悬赏 / 战术特训的发牌载荷（卡面那 135 句话，认「悬赏决策」屏用；ADR-0040） */
const bounties = ref<AutochessBountiesFile | null>(null);
/**
 * 机变「选卡档」的档位名 + 非悬赏奖励文案（95 + 31 条，ADR-0068）。
 *
 * 为什么需要：R11 那一档的 6 项是 `allybuff_select_1` 这种**代号**，悬赏表里查不到，
 * 于是记录板与选卡行只能写代号（用户 2026-12-02）。这张表把它翻成「列装 / 战术决策」。
 */
const choiceEffects = ref<AutochessChoiceEffectsFile | null>(null);
const loaded = ref(false);
const loadError = ref("");
/** 富文本样式 / 术语表（能力条目里的 `<$术语>` 靠它上色与写释义；拿不到就只丢标记、不上色） */
const constants = ref<RichTextData | null>(null);

/**
 * 一局的记录板（落 config.hudRun，重启 / 重开窗口都不丢）。
 *
 * ⚠️ 这里面**只有回合手记还是手填的**：本局那 3 类、首领、禁用盟约、战场都由「识别」与
 * 出怪识别（内存）写进来 —— HUD 里没有设置态（ADR-0037 §14），所以别在这儿加手填控件。
 */
const run = ref<HudRun>(emptyHudRun());
/** 当前展开成员图标的类型（同一时刻只展开一个） */
const expandedType = ref<string | null>(null);
/** 正在看详情的敌人（点小图标 → 小卡） */
const detailId = ref<string | null>(null);

// ---- 出怪识别（只读游戏内存，ADR-0042）----
//
// 这张表是**游戏自己摆进场景里的**：15 个回合各出什么、各几只，一次读完（Rust `memrounds`）。
// 它有两处用处，都在这一块里：
//   ① 「回合计数」表：**只填还没手记的格子**（手记永远优先，见 `ledgerRows`）；
//   ② 「本回合实际出怪」：当前回合各敌人实际几只，替换掉「战力公式预测」的 `×N`。
/**
 * **开发构建**的闸门（`pnpm dev` / Tauri 开发模式为 true，`pnpm build` 出来的发布版为 false）。
 *
 * 只有「内存转储」这一页挂在它上面：那一页是排查用的，发行版不留。
 * （敌人四维的内存读数 2026-12-06 起不再上屏，改成异常写 `app.log`，见下面的 `enemyStatAnomalyOf`。）
 */
const DEV_BUILD = import.meta.env.DEV;
/** 最近一份识别状态（`live` = 有排期）。Rust 每 500 ms 点读，变了才推 */
const live = ref<LiveRounds | null>(null);
/** 每秒走一次的表：倒计时（`forceEndTs − now`）得靠它，不能只在数据变化时算（ADR-0043） */
const nowMs = ref(Date.now());

// ---- 赛季闸（ADR-0187）----
//
// 版本闸（ADR-0183）只看 `GameAssembly.dll` / `global-metadata.dat` 的大小：**只换活动数据的补丁**
// 它会放行。那种补丁恰恰是换季的常态 —— 偏移照旧能读、抓包照旧能解，但数据包里那 26 条盟约的
// `identifier → bondId` 映射、策略 / 机变 / 悬赏的条目都已经换了人，于是界面会把**别的条目**的
// 名字与正文画上来。这里按「明确的证据」降级，证据由 Rust 从对局帧的 `stageId` 前缀给出。
/** 数据包与这一局不同季 */
const seasonMismatch = computed(() => live.value?.season?.state === "mismatch");
/** 数据包对应哪一季（`act3autochess`） */
const seasonExpected = computed(() => live.value?.season?.expectedAct ?? "");
/** 这一局是哪一季（对局帧里看到的） */
const seasonSeen = computed(() => (live.value?.season?.observedActs ?? []).join(" / "));

/**
 * 换季降级：**跨赛季会重排的表不再查名字**（ADR-0187）。
 *
 * 两类处理：
 *   · 盟约表要留着**枚举**（26 个位置），所以不整张丢掉，只把文字 / 图标换成 id；
 *   · 策略 / 策略效果 / 悬赏 / 机变四张表是「id → 人话」的纯查表，直接清空 —— 各处本来就有
 *     「查不到就写 id，不编」的兜底（ADR-0167 / 0170 / 0172），界面会退回代号。
 *
 * 棋子与干员的 `charId` 映射不动：那是全游戏稳定的表，跨赛季不变（用户 2026-12-12 选的这一档）。
 */
function degradeSeasonTables() {
  bonds.value = bonds.value.map((b) => ({
    ...b,
    // 名字换成 id：换季之后同一个 `identifier` 可能已经是别的盟约，写中文名就是错数据
    name: b.bondId,
    iconId: "",
    desc: "",
    effectDesc: "",
    effectName: "",
  }));
  bandsFile.value = null;
  bandEffectsFile.value = null;
  bounties.value = null;
  choiceEffects.value = null;
}
watch(seasonMismatch, (bad) => {
  if (bad) degradeSeasonTables();
});

/** 实机状态那一行（阶段 / 回合 / 倒计时 / 生命 / 漏怪；口径在 `liveRounds.statusViewOf`） */
const statusView = computed(() => statusViewOf(live.value, nowMs.value));

/**
 * 实机回合 → 记录板的「当前回合」（ADR-0043）。
 *
 * 玩家的回合号原来只能手点；现在服务端每拍告诉我们第几回合，就跟着它走。
 * **只在回合号变化时动**：否则用户点开别的回合看成员，会被下一次推送拽回去。
 */
const liveRound = computed(() => liveRoundOf(live.value));


// ---- 对局记录（ADR-0047）/ 对局历史（ADR-0065）----
//
// 每位玩家一块可折叠卡片：策略 / 每回合布阵 / 盟约人数 / 漏怪明细。**自己排第一且默认展开**，
// 别人默认折叠。数据是 Rust 在点读循环里按回合攒的（多窗口共用同一份，见 `memrounds.rs::RecBook`），
// 这里只做「id → 人话」与折叠状态。
//
// 历史是同一个组件的**第二 / 第三段视图**（ADR-0065）：`live` 看本局，`list` 看 `matches\` 里的
// 每一局，`detail` 看其中一局。详情不另写一套卡片 —— 它把落盘 JSON 还原成「记录板当时那份输入」
// （`matchSourceOf`），下面那段卡片标记原样复用，画的就是同一套东西。
/** 棋子表（`chess_*` → 干员 / 等阶）与策略表（`band_*` → 名字 / 总生命）；拿不到就只写 id */
const chessFile = ref<ChessesFile | null>(null);
/**
 * 干员**花名册**（`operators.json`，473 人：`id` → `name`）。
 *
 * 只给**自选（DIY）棋子**用（ADR-0115）：自选位补出来的干员可能不在本模式的棋子池里
 * （`autochess_chesses.json` 只收 121 名），名字要从这张全量表查。
 */
const rosterFile = ref<OperatorRosterFile | null>(null);
/** 卫戍特质表（`garrisonIds` → 正文 / 时机）：棋子图鉴的详情用（ADR-0089） */
const garrisonsFile = ref<GarrisonsFile | null>(null);
const bandsFile = ref<BandsFile | null>(null);
/** 策略**效果**全表（`aceffect_band*`，74 条）：`skillId` 的名字从这里来（含独立 `BAND_SKILL`） */
const bandEffectsFile = ref<BandEffectsFile | null>(null);

/** 记录块现在画哪一段（ADR-0065 / ADR-0177）：只剩「历史」两层 —— 列表 → 详情 */
const recView = ref<"list" | "detail">("list");
/** 详情这一局的摘要（列表点进来时带过来，标题行不用等 JSON） */
const histMatch = ref<MatchSummary | null>(null);
/** 详情这一局的整份 JSON（`records` 从这里进卡片） */
const histFile = ref<MatchFile | null>(null);
const histLoading = ref(false);
/** 读这一份失败（致命：没有 records 可画，详情里只写原因） */
const histError = ref("");
/** 删除这类动作失败（不致命：卡片照常看，只在详情头里补一句） */
const histAction = ref("");
/** 列表重新扫描的信号（这一局刚落盘时 +1） */
const histTick = ref(0);
/** 详情里「删除」的两次确认（窗口不抢焦点，没有弹窗可弹） */
const histDeleteArmed = ref(false);
let histDeleteTimer = 0;

/** `Records` 本身：本局读内存那份，详情读磁盘那份（没进对局 / 还没读到就是 null） */
const recRecords = computed(() => {
  if (recView.value === "detail") return histFile.value?.records ?? null;
  return recordsOf(live.value);
});
/** 「自己」是 4 人里的哪一个：`Records.selfIndex` → `SceneGameData.selfIndex` → 0 */
const recSelf = computed(() => {
  if (recView.value === "detail") {
    return histFile.value ? matchSourceOf(histFile.value).selfIndex : histMatch.value?.selfIndex ?? 0;
  }
  return selfIndexOf(recRecords.value, live.value);
});

/** 最近一次拉到的抓包状态（`null` = 还没拉到过，或老后端没有这条命令）。日志见下面「网络旁路」
 *
 * 放在这里（而不是网络旁路那一节）：下面 `chessResolver` 先用到它，而 `recViews` 会被一支
 * `immediate` 的 watch 在 setup 期就读到 —— 声明晚了就是 TDZ 报错，整页起不来。
 */
const net = ref<NetState | null>(null);
/** `300` 解出来的那一批里的「本局身份」（`net.scene`；`null` = 还没抓到） */
const netScene = computed(() => net.value?.scene ?? null);
/**
 * 棋子身份 resolver（ADR-0211）：静态棋子表 + 花名册 + 本局/历史 `netScene` 的每人 DIY。
 *
 * 自选棋子（ADR-0115）在静态数据里是空壳：谁把哪个干员放进第几号自选位只有抓包 `300` 的
 * squad 知道，而且**每人一份**。本局用内存里那份 `netScene`，历史详情用落盘 JSON 里那一份
 * （老存档没有 → 自选位仍画裸 id）。squad 记的是基础阶 `_a`、板上精英化后是 `_b`，归一在
 * `chessIdentity.ts` 里做，`HudApp` 不再自己收键。
 */
const chessResolver = computed<ChessResolver>(() =>
  createChessResolver({
    charChesses: chessFile.value?.charChesses ?? [],
    trapChesses: chessFile.value?.trapChesses ?? [],
    operators: rosterFile.value?.operators ?? [],
    players:
      recView.value === "detail"
        ? (histFile.value?.netScene?.players ?? [])
        : (netScene.value?.players ?? []),
  }),
);
/** 历史详情这一局**被禁的盟约**（ADR-0154）：抓包 `300` 的 `bannedBonds` 优先（服务端权威），
 * 落盘里没有就退内存那份 `scene.bannedBonds`，再退记录板抄的 `hudRun.bannedBonds`。
 * 名字 / 字形从 `autochess_bonds.json` 查（查不到只写 id，不编）。
 */
const histBans = computed<{ id: string; name: string; iconId: string | null }[]>(() => {
  const f = histFile.value;
  const ids = f?.netScene?.bannedBonds?.length
    ? f.netScene.bannedBonds
    : f?.scene?.bannedBonds?.length
      ? f.scene.bannedBonds
      : (f?.hudRun?.bannedBonds ?? []);
  return ids.map((id) => {
    const b = bonds.value.find((x) => x.bondId === id);
    return { id, name: b?.name ?? id, iconId: b?.iconId || null };
  });
});
/** 详情头那一排盟约里的一条（ADR-0154：全部盟约，标出本局是否禁用） */
interface HistBondItem {
  id: string;
  name: string;
  iconId: string | null;
  banned: boolean;
}
/**
 * 详情头的**全部盟约**，分「核心 / 附加」两份（ADR-0154）。
 *
 * 用户 2026-12-10：「还是分核心盟约和附加盟约两块，可用的用青绿色，禁用的就用现在的样式」——
 * 所以这里给的是**整本盟约表**（26 条），不是只给禁用那 10 条：
 *   · 核心 = `bondGroupOf(bond) === "core"`（阵营盟约，激活要 3 人）；
 *   · 附加 = 其余（功能盟约 + 特殊盟约），与游戏「确认本局信息」页的分组同一口径（`usableBonds`）；
 *   · 组内顺序 = `autochess_bonds.json` 的顺序（`identifier` 序），但**可用在前、禁用在后**
 *     （用户 2026-12-10：「注意排序，禁用的盟约放后面」）；两段内部保持数据序。
 * 静态表里查不到的禁用 id（表没加载全 / 新赛季）补进附加组，不把读到的信息丢掉。
 */
const histBondGroups = computed<{ key: "core" | "additional"; title: string; items: HistBondItem[] }[]>(() => {
  const banned = new Set(histBans.value.map((b) => b.id));
  const known = new Set(bonds.value.map((b) => b.bondId));
  const groups: { key: "core" | "additional"; title: string; items: HistBondItem[] }[] = [
    { key: "core", title: "核心盟约", items: [] },
    { key: "additional", title: "附加盟约", items: [] },
  ];
  for (const b of bonds.value) {
    const item: HistBondItem = {
      id: b.bondId,
      name: b.name,
      iconId: b.iconId || null,
      banned: banned.has(b.bondId),
    };
    (bondGroupOf(b) === "core" ? groups[0] : groups[1]).items.push(item);
  }
  for (const b of histBans.value) {
    if (!known.has(b.id)) groups[1].items.push({ ...b, banned: true });
  }
  // **可用在前、禁用在后**（用户 2026-12-10）—— 两段内部保持数据顺序（`Array#sort` 是稳定排序）
  for (const g of groups) g.items.sort((a, b) => Number(a.banned) - Number(b.banned));
  return groups.filter((g) => g.items.length);
});
/**
 * 这份历史**有没有落盘出怪排期**（ADR-0154）。
 *
 * 2026-12-10 起才写这一格；旧存档没有 → 展开回合时写一句事实，不拿空表冒充「这回合不出怪」。
 */
const histHasSchedule = computed(() => {
  const r = histFile.value?.rounds;
  return !!r && Object.keys(r).length > 0;
});
/** 折叠状态的清空键：换局（本局）或换文件（详情）才清，同一局里后到的拍不动它 */
const recResetKey = computed(() =>
  recView.value === "detail"
    ? `hist:${histMatch.value?.file ?? ""}`
    : `live:${live.value?.status?.addr ?? ""}`,
);

/**
 * id → 人话 的查表口子（内核 `hudRecords.ts` 只认这一个接口，不碰 fetch）。
 * **不含棋子身份**：棋子的名字 / 干员 / 等阶 / 道具位走 `chessResolver`（ADR-0211）。
 */
const recLook = computed<RecLook>(() => {
  const bondByName = new Map(bonds.value.map((b) => [b.bondId, b]));
  // **棋子 → 它属于哪些盟约**（`CharChess.bondIds`）：记录里每条盟约的悬停要靠它写「谁撑起来的」。
  // 用户 2026-12-02：「R2 根本没有独行干员，怎么激活了」——独行只要 1 人，卡片上只有一个数字，
  // 把撑起它的干员名写进悬停（那一局是 1★ 的艾丝黛尔）就不必再猜。
  //
  // 换季（ADR-0187）时这张归属表也是旧季的：宁可只写人数，也不能把干员挂到错的盟约上。
  const bondsByChess = new Map<string, string[]>();
  if (!seasonMismatch.value) {
    for (const c of chessFile.value?.charChesses ?? []) {
      if (c.bondIds?.length) bondsByChess.set(c.chessId, c.bondIds);
    }
  }
  // **数字盟约 id → 字符串 bondId**：服务端那份层数表只给 `bondIdentifier`（1..=26），
  // 界面按 `bondId`（`yanShip`…）对，所以这里建一份索引（ADR-0047 §3.3）。
  // 换季时这条映射**未知**（同一个数字可能已经是别的盟约）：不建索引，层数那一列按
  // 「没读到」处理 —— 写一个错的 bondId 会让层数挂到别的盟约名下（ADR-0187）。
  const bondIdByIdent = new Map<number, string>();
  if (!seasonMismatch.value) {
    for (const b of bonds.value) {
      if (typeof b.identifier === "number") bondIdByIdent.set(b.identifier, b.bondId);
    }
  }
  const bandByName = new Map((bandsFile.value?.bands ?? []).map((b) => [b.bandId, b]));
  // **效果 id → 策略 / 效果名**（`aceffect_band*`）：`RunTimeScenePlayerData.skillStatus.skillId`
  // 里存的就是这个 —— 2026-11-28 21:00 那局实测，band_random（追随者们）每回合换的值是
  // `aceffect_band_86 / 97 / 90 / 99 / 22 / 72`，正好分别是布丁 / 铃兰 / 苏苏洛 / 缪尔赛思 /
  // 阿米娅 / 它自己。
  const effectById = new Map((bandEffectsFile.value?.effects ?? []).map((e) => [e.effectId, e]));
  // **等级变体 → 策略本体**（用户 2026-11-29：「R12 显示的溃心领域是技能名，真实的策略名应该是
  // 妮芙」）：效果表里有 13 条 `bandId` 为空（`溃心领域-2/3/4 级`、`重点监护-2/3 级`…）—— 它们
  // 不是「独立技能」，而是某条策略技能的升级档，效果名与那条策略的基础效果名**完全一样**。
  // 61 条策略的基础效果名互不重复，所以按 `effectName` 就能对回本体；**撞名就不猜**（记 null），
  // 宁可按效果名显示，也不能把别人的策略名安上去。
  const bandByEffectName = new Map<string, NonNullable<typeof bandsFile.value>["bands"][number] | null>();
  for (const b of bandsFile.value?.bands ?? []) {
    const key = (b.effectName ?? "").trim();
    if (!key) continue;
    bandByEffectName.set(key, bandByEffectName.has(key) ? null : b);
  }
  // 兜底：效果表没加载到（旧构建 / fetch 失败）时，仍能靠策略表把「自己的效果」对回策略，
  // 只是那 13 条等级变体会退成裸 id —— 不能因为一张表没来就整块策略名全丢。
  const bandByEffectId = new Map((bandsFile.value?.bands ?? []).map((b) => [b.effectId, b]));
  return {
    bond: (id) => {
      const b = bondByName.get(id);
      return b ? { name: b.name, iconId: b.iconId ?? null } : null;
    },
    bondIdent: (ident: number) => bondIdByIdent.get(ident) ?? null,
    bondsOfChess: (id: string) => bondsByChess.get(id) ?? [],
    band: (id) => {
      const b = bandByName.get(id);
      return b ? { name: b.bandName, hp: b.totalHp, desc: b.effectDesc || b.bandDesc } : null;
    },
    bandByEffect: (id) => {
      const e = effectById.get(id);
      // 等级变体按效果名对回策略本体（`e.bandId` 为空的那些）；对不上 / 撞名就当没有
      const alias =
        e && !e.bandId ? bandByEffectName.get((e.effectName ?? "").trim()) ?? undefined : undefined;
      const b = (e?.bandId ? bandByName.get(e.bandId) : undefined) ?? alias ?? bandByEffectId.get(id);
      if (!e && !b) return null;
      return {
        // 能对上策略就用策略 id（「策略真的换了」按它比）；效果表里也没有的才退回效果 id
        bandId: b?.bandId ?? e?.effectId ?? id,
        name: b?.bandName ?? e?.effectName ?? id,
        hp: b?.totalHp ?? 0,
        desc: b ? b.effectDesc || b.bandDesc : e?.effectDesc ?? "",
        effectName: e?.effectName ?? b?.effectName ?? null,
      };
    },
    enemy: (id) => nameOf(id),
  };
});

/** 策略 id → 名字 + 图标（历史条目的策略图标用；查不到就照实写 id、不画图） */
function bandInfoOf(id: string): { name: string; iconId: string | null } {
  const b = bandsFile.value?.bands.find((x) => x.bandId === id);
  if (b) return { name: b.bandName, iconId: b.bandIconId || null };
  return { name: recLook.value.band(id)?.name ?? id, iconId: null };
}

/** 特训类型 → 名字 + 客户端图标（缺项时只写 id、不画图标） */
function enemyTypeInfo(type: string): { type: string; name: string; short: string; icon: string } {
  const t = acEnemies.value?.enemyTypeDatas?.[type];
  const name = t?.name ?? type;
  return { type, name, short: name.replace(/^特训敌人·/, ""), icon: t?.icon ?? "" };
}

/** 4 位玩家的展示行（自己第一、其余按序号；细节口径全在 `playerViewsOf`） */
const recViews = computed(() =>
  playerViewsOf(recRecords.value, chessResolver.value, recLook.value, recSelf.value),
);

/**
 * `enemyId` → 悬赏卡（**谁选了哪个悬赏**那一行要写卡名，不能只写敌人 id）。
 *
 * 悬赏卡的载荷里带 `enemyId`（`autochess_bounties.json`），内存里 `preparationStatus[uid].effectEnemies`
 * 也是敌人 id —— 两边一对就是「这张卡是被谁选的」（用户 2026-11-26 的要求）。
 *
 * ⚠️ **一张敌人可能挂好几张卡**（实机表里有 16 个 id 是重复的，例如 `enemy_1041_lazerd_2`
 * 同时是「悬赏·飞行I」「法术大师A2·悬赏」「法术大师A2·多轮战术特训」）。内存只给敌人 id，
 * 分不出是这三张里的哪一张 —— 所以**全写上**（`A / B`），不许只挑第一张冒充答案
 * （用户 2026-11-27 报「我选的重弩突袭者，显示的却是别的」时就有一半是这种撞车）。
 */
/**
 * `key` → 悬赏卡（**选卡**那条流水用）。
 *
 * `playersQueue[].choice` 是候选下标，Rust 已经把它换成卡 id（`enemyeffect_3_5_e`）——
 * 那是 `autochess_bounties.json` 的 `key`，所以这里按 `key` 建表（而不是按 `enemyId`：
 * 一张卡可能不加怪，那就没有 enemyId）。
 */
const recBountyByKey = computed(() => {
  const m = new Map<string, { title: string; enemyName: string; enemyId: string | null }>();
  for (const e of bounties.value?.entries ?? []) {
    if (e.key && !m.has(e.key)) {
      m.set(e.key, {
        title: e.title ?? e.key,
        enemyName: e.enemyName ?? "",
        enemyId: e.enemyId ?? null,
      });
    }
  }
  return m;
});

/** 机变档位 id（`302.spId`）→ 档名（`hardbuff_select_1` = 战术决策，ADR-0068） */
const choiceInfoByKey = computed(
  () => new Map((choiceEffects.value?.choices ?? []).map((c) => [c.key, c])),
);
/** 非悬赏奖励 id（`allybuff_select_*`）→ 卡名 / 卡面正文 */
const choiceEffectByKey = computed(
  () => new Map((choiceEffects.value?.effects ?? []).map((e) => [e.key, e])),
);
/** 棋子 id（`chess_item_*`）→ `trapChesses` 那一条（装备 / 法术的名字、阶数与图标键） */
const trapChessByKey = computed(() => {
  const m = new Map<string, NonNullable<ChessesFile["trapChesses"][number]>>();
  for (const c of chessFile.value?.trapChesses ?? []) m.set(c.chessId, c);
  return m;
});

/**
 * 选卡 id → **非悬赏奖励**（ADR-0068）：R11 那 6 项里除了悬赏怪，还有装备 / 策略奖励。
 *
 * 三族按数据分开：① 棋子（`chess_item_*`）：`trapChesses` 给中文名 + 阶数，图标键就是 `charId`；
 * ② 策略奖励（`allybuff_select_*`）：`effectName` + `effectDesc`（客户端那套 deco 图没解，只有文字）；
 * ③ 只剩档位能对上（`hardbuff_select_1`）：写档名（战术决策），不假装知道具体奖励。
 *
 * 悬赏卡（`enemyeffect_*`）不归这里管 —— 调用方先查 `recBountyByKey`，那边有敌人名。
 */
function pickRewardOf(key: string): RecPickReward | null {
  const trap = trapChessByKey.value.get(key);
  if (trap) {
    const magic = trap.itemType === "MAGIC";
    return {
      key,
      name: trap.charName ?? key,
      desc: "",
      kind: magic ? "spell" : "equip",
      icon: trap.charId ?? null,
      tier: trap.tier ?? 0,
      kindLabel: magic ? "法术" : "装备",
    };
  }
  const eff = choiceEffectByKey.value.get(key);
  if (eff) {
    return {
      key,
      name: eff.name,
      desc: eff.desc,
      kind: "buff",
      icon: null,
      tier: 0,
      kindLabel: "策略奖励",
    };
  }
  const choice = choiceInfoByKey.value.get(key);
  if (choice) {
    return {
      key,
      name: choice.name,
      desc: choice.desc,
      kind: "choice",
      icon: null,
      tier: 0,
      kindLabel: "档位",
    };
  }
  return null;
}

/**
 * 一个选卡 id → 「界面上写什么」（ADR-0068）：悬赏卡敌人名 > 非悬赏奖励名 > 原始 id。
 *
 * `known` 只表示「查到了人话」，不是「选没选」—— 还没选（`choice < 0`）由调用方自己判。
 */
function describePick(unitId: string): {
  label: string;
  enemyId: string | null;
  card: { title: string; enemyName?: string; enemyId: string | null } | null;
  reward: RecPickReward | null;
  known: boolean;
} {
  const card = recBountyByKey.value.get(unitId) ?? null;
  if (card) {
    return { label: pickLabel(card), enemyId: card.enemyId, card, reward: null, known: true };
  }
  const reward = pickRewardOf(unitId);
  if (reward) return { label: reward.name, enemyId: null, card: null, reward, known: true };
  return { label: unitId, enemyId: null, card: null, reward: null, known: false };
}

/** 这位玩家的**选卡流水**（谁在悬赏档里选了哪张；直接读出来的，不是反推） */
function recPicksOf(owner: number): RecPickView[] {
  return picksOfOwner(recRecords.value, owner, {
    nameOf: (id) => nameOf(id),
    cardOfKey: (key) => recBountyByKey.value.get(key) ?? null,
    rewardOf: (key) => pickRewardOf(key),
  });
}

/** 记录板「选卡」那条的悬停：悬赏卡写卡名与加怪，装备 / 策略奖励写类型 + 阶数 + 卡面正文 */
function recPickTip(k: RecPickView): string {
  const head = `第 ${k.round} 回合，玩家 ${k.owner} 选了「${k.label}」`;
  const tail = k.slot >= 0 ? `\n槽位 ${k.slot}` : "";
  if (k.enemyId) {
    return head + (k.card ? `\n悬赏卡：${k.card}` : "") + tail + `\n这张卡加的怪：${k.name}`;
  }
  if (k.reward) {
    const r = k.reward;
    const bits = [r.tier > 0 ? `${r.tier} 阶` : "", r.desc].filter(Boolean);
    return (
      `${head}\n${r.kindLabel}${bits.length ? ` · ${bits.join(" · ")}` : ""}` +
      tail +
      (k.card ? `\n悬赏卡：${k.card}` : "")
    );
  }
  // 悬赏卡对上了、但这张卡不加怪（纯增益类）：有卡名可写，不算「查不到」
  if (k.card) return head + `\n悬赏卡：${k.card}` + tail + "\n（纯增益，不加怪）";
  return head + `\n（未识别）` + tail;
}

/** 详情头最后一行用的规模摘要：「3 人 · 12 回合 · 漏 2」（历史那份记录） */
const recSummary = computed(() => recordsSummaryOf(recViews.value));
/** 本局获得的奖杯（ADR-0206；老存档没有 → 0，不画） */
const recTrophy = computed(() => recRecords.value?.trophy ?? 0);

// ---- 历史视图的动作：进列表 / 进详情 / 回列表 / 删除（ADR-0065、ADR-0108）----
/** 进列表：列表组件挂载即自己扫一遍，这里只切视图 */
function openHistoryList(): void {
  recView.value = "list";
  histMatch.value = null;
  histFile.value = null;
  histError.value = "";
  histAction.value = "";
}
/** 点列表里的一行：读整份 JSON，再切详情（读失败就停在详情页把原因写出来，不退回列表） */
async function openHistory(m: MatchSummary): Promise<void> {
  recView.value = "detail";
  histMatch.value = m;
  histFile.value = null;
  histError.value = "";
  histAction.value = "";
  histLoading.value = true;
  histDeleteArmed.value = false;
  try {
    histFile.value = await api.historyGet(m.file);
  } catch (e) {
    histError.value = errText(e);
  } finally {
    histLoading.value = false;
  }
}
/** 删除当前详情（两次确认）；删掉之后回列表并重扫 */
function askDeleteHist(): void {
  if (!histMatch.value) return;
  if (histDeleteArmed.value) {
    void doDeleteHist();
    return;
  }
  histDeleteArmed.value = true;
  window.clearTimeout(histDeleteTimer);
  histDeleteTimer = window.setTimeout(() => {
    histDeleteArmed.value = false;
  }, 3000);
}
async function doDeleteHist(): Promise<void> {
  const m = histMatch.value;
  if (!m) return;
  histDeleteArmed.value = false;
  histAction.value = "";
  try {
    await api.historyDelete(m.file);
    histTick.value += 1;
    openHistoryList();
  } catch (e) {
    // **不切视图**：文件还在，卡片照常看；失败原因写在详情头下面
    histAction.value = `删不掉 ${m.file}：${errText(e)}`;
  }
}
/** 详情头第一行的三样：时间段 / 时长 / 奖杯（落盘摘要就够，不用等整份 JSON） */
const histStamp = computed(() => (histMatch.value ? stampOf(histMatch.value.startedAt) : ""));
const histDuration = computed(() => (histMatch.value ? durationOf(histMatch.value) : ""));
/** 这一局的结算结论（ADR-0174）：`records.settle`，老存档 / 中途退出没有就是空 */
const histSettle = computed(() => histFile.value?.records?.settle ?? null);
const histSettleText = computed(() => settleTextOf(histSettle.value));
const histSettleFail = computed(() => settleFailed(histSettle.value));

/**
 * 结算称号（ADR-0192）：`records.titles` 的图标 id → 表项，按玩家分组。
 *
 * 只画能对上表的；对不上就不画（不拿 `comment_icon_*` 冒充中文名）。老存档没有这一格 → 整段不画。
 * 玩家优先按 uid 对（`netScene.players` 有 uid→index），uid 对不上才退回名片上的 `owner`。
 */
const histTitleGroups = computed(() => {
  const rows = histFile.value?.records?.titles ?? [];
  if (!rows.length) return [];
  const uidIndex = new Map(
    (histFile.value?.netScene?.players ?? []).map((p) => [p.uid, p.index] as const),
  );
  const byOwner = new Map<number, { pic: string; txt: string; type: string; rank: number; tip: string }[]>();
  for (const r of rows) {
    const info = titleByPic(r.pic) ?? titleById(r.pic);
    if (!info) continue;
    let owner = r.owner;
    if (!(owner >= 1 && owner <= 4)) owner = uidIndex.get(r.uid) ?? 0;
    if (!(owner >= 1 && owner <= 4)) continue;
    const list = byOwner.get(owner) ?? [];
    if (list.some((t) => t.pic === info.picId)) continue;
    list.push({
      pic: info.picId,
      txt: info.txt,
      type: info.type,
      rank: info.rank,
      tip:
        `${titleTypeLabel(info.type)} · ${info.txt}` +
        (info.rank === 0 ? "（特殊）" : info.rank === 2 ? "（高档）" : "（低档）") +
        `\n获得条件：${info.cond}`,
    });
    byOwner.set(owner, list);
  }
  const typeOrder = ["BOND", "KILL", "EQUIP", "COIN", "CHAR", "DAMAGE"];
  return recViews.value
    .filter((v) => (byOwner.get(v.index)?.length ?? 0) > 0)
    .map((v) => ({
      key: v.index,
      label: `P${v.index} ${v.title}`,
      items: (byOwner.get(v.index) ?? []).sort(
        (a, b) => typeOrder.indexOf(a.type) - typeOrder.indexOf(b.type),
      ),
    }));
});

/**
 * 首领 / 隐藏首领 / 模式：id **在这里换成名字**（`bossName` / `modeLabelOf`）。
 * 内核不碰数据表，界面也不该把 `boss_11` / `mode_multi_abyss` 这种 id 直接印给玩家（ADR-0063）。
 */
const histBoss = computed(() => (histMatch.value?.bossId ? bossName(histMatch.value.bossId) : ""));
const histHidden = computed(() =>
  histMatch.value?.hiddenBossId ? bossName(histMatch.value.hiddenBossId) : "",
);
const histModeName = computed(() =>
  histMatch.value?.modeId ? modeLabelOf(histMatch.value.modeId) : "",
);
/** 本局抽中的 3 类特训：名字 + 客户端类型图标（详情头与历史列表同一套） */
const histTypeRows = computed(() => (histMatch.value?.enemyTypes ?? []).map(enemyTypeInfo));
/**
 * 详情头的战场缩略图：取该战场的**常规场地**（`fields.index === 1`，与游戏「确认本局信息」页
 * 右上角那张同一张；910 × 512）。只用来认图，不是这一局的实时地图。
 */
const histField = computed(() => {
  const entry = battlefieldOf(stages.value, histMatch.value?.battlefieldNo);
  return entry?.fields.find((f) => f.index === 1) ?? null;
});
const histFieldUrl = computed(() =>
  histField.value ? `/stage-act3/${histField.value.file}` : "",
);
const histFieldLabel = computed(() => {
  const entry = battlefieldOf(stages.value, histMatch.value?.battlefieldNo);
  return entry?.label ?? (histMatch.value?.battlefieldNo ? `战场 #${histMatch.value.battlefieldNo}` : "");
});
/** 详情头最后一行：战场（没有图时才退回编号）/ 模式 / 规模（种子不再上屏） */
const histMetaLine = computed(() => {
  const m = histMatch.value;
  if (!m) return "";
  const parts: string[] = [];
  if (!histFieldUrl.value && m.battlefieldNo) parts.push(`战场 #${m.battlefieldNo}`);
  if (histModeName.value) parts.push(histModeName.value);
  if (recSummary.value) parts.push(recSummary.value);
  return parts.join(" · ");
});
/**
 * 这一局刚落盘（结算 / 中途退出都会写一份）→ 让历史列表重扫一遍。
 *
 * 列表没开着时它只是把一个计数 +1，不读盘；开着时组件 watch 到就重扫 —— 于是「打完一局，
 * 列表里立刻多一行」，不用手点刷新（也没有刷新按钮：窗口不抢焦点，少一个可点的东西）。
 */
watch(
  () => live.value?.session?.saved ?? "",
  (saved) => {
    if (saved) histTick.value += 1;
  },
);
/** 折叠状态：玩家序号 → 折起来了没有。默认「自己展开、别人折叠」（`collapsedOf`） */
const recCollapsed = ref<Record<number, boolean>>({});
/**
 * 折叠状态的维护**只有这一支**（ADR-0065 把「换局清空」与「新玩家补默认」合成一处）：
 * 清空键变了（换局 / 换一份历史文件）就整份丢掉重来；同一局里只管补新出现的玩家，
 * 用户手动折 / 展过的要留着；名单里已经没有的人顺手摘掉。
 */
let recCollapsedKey = "";
watch(
  [recResetKey, recViews],
  ([key, rows]) => {
    const reset = key !== recCollapsedKey;
    recCollapsedKey = key;
    const next: Record<number, boolean> = reset ? {} : { ...recCollapsed.value };
    let dirty = reset;
    const alive = new Set(rows.map((p) => p.index));
    for (const k of Object.keys(next)) {
      if (!alive.has(Number(k))) {
        delete next[Number(k)];
        dirty = true;
      }
    }
    for (const p of rows) {
      if (next[p.index] === undefined) {
        next[p.index] = collapsedOf(p);
        dirty = true;
      }
    }
    if (dirty) recCollapsed.value = next;
  },
  { immediate: true },
);
function recIsOpen(index: number): boolean {
  return !recCollapsed.value[index];
}
function recToggle(index: number) {
  recCollapsed.value = { ...recCollapsed.value, [index]: !recCollapsed.value[index] };
}
/** 玩家卡内的四个明细子段（漏怪 / 一次性道具 / 商店 / 卖出）各自可折叠；默认展开。 */
type RecSectionKind = "escapes" | "items" | "shop" | "sells";
const recSectionFolded = ref<Record<string, boolean>>({});
watch(recResetKey, () => {
  recSectionFolded.value = {};
});
function recSectionKey(index: number, kind: RecSectionKind): string {
  return `${index}:${kind}`;
}
function recSectionOpen(index: number, kind: RecSectionKind): boolean {
  return !recSectionFolded.value[recSectionKey(index, kind)];
}
function recSectionToggle(index: number, kind: RecSectionKind) {
  const key = recSectionKey(index, kind);
  recSectionFolded.value = { ...recSectionFolded.value, [key]: !recSectionFolded.value[key] };
}
/**
 * 一回合的悬停：布阵 / 备战区分开列（卡片上只画头像与阶数，名字在悬停里 —— 用户 2026-11-25）。
 *
 * 站位没读到时干员全在布阵那一段（`splitChess` 的老口径），这里补一句说明，
 * 免得看成「这一局全上场了」。
 */
function recChessTip(row: RecRoundView): string {
  const label = row.round ? `第 ${row.round} 回合` : "现在";
  if (!row.chess.length) return `${label}：还没读到布阵`;
  const names = (list: RecRoundView["field"]) =>
    list.map((c) => `${c.name}${c.tier ? ` ${c.tier}阶` : ""}`).join("、");
  const placed = row.chess.some((c) => c.kind === 0 && c.posKnown);
  const parts = [`布阵 ${row.field.length}：${names(row.field)}`];
  if (row.bench.length) parts.push(`备战区 ${row.bench.length}：${names(row.bench)}`);
  if (!placed) parts.push("站位没读到");
  return `${label} · ${parts.join("；")}`;
}
/**
 * 卡片里画哪几行：有历史就画历史（每回合三行：头信息 / 布阵 / 备战区）；
 * 只有当前那一拍（准备阶段 / 刚进对局）就画一行「现在」。两处同一种形状，模板只写一遍。
 */
function recRowsOf(p: RecPlayerView): RecRoundView[] {
  if (p.rounds.length) return p.rounds;
  if (!p.chess.length && !p.bonds.length) return [];
  return [{ round: 0, chess: p.chess, field: p.field, bench: p.bench, bonds: p.bonds, shopLv: p.shopLv > 0 ? p.shopLv : undefined }];
}
/**
 * 历史详情某一回合的**实际出怪配置**（ADR-0154）：落盘 `rounds` 里这一回合的行，按敌人合并只数。
 *
 * 与实况窗「本回合出怪」同一份排期（`compositionOfEntries`）；旧存档没有 `rounds` 这一格 → 空数组，
 * 界面画一句事实，不拿空表冒充「这回合不出怪」。
 */
function recSpawnOfRound(round: number): { key: string; count: number }[] {
  if (!round) return [];
  return compositionOfEntries(histFile.value?.rounds?.[String(round)]);
}
/** 这一回合一共出几只（行首那个数） */
function recSpawnTotalOfRound(round: number): number {
  return recSpawnOfRound(round).reduce((n, e) => n + e.count, 0);
}
/** 出怪那一行的悬停：逐条写「名字 ×N」，与行里的 chip 同口径 */
function recSpawnTipOfRound(round: number): string {
  const list = recSpawnOfRound(round);
  if (!list.length) return "";
  return `第 ${round} 回合出怪 ${recSpawnTotalOfRound(round)} 只：${list
    .map((e) => `${nameOf(e.key)}×${e.count}`)
    .join("、")}`;
}
/** 策略那一行的悬停：策略名 + 总生命 + 效果正文（正文里的 `\n` 是数据集自己的换行标记） */
function recBandTip(p: RecPlayerView): string {
  const trail = bandTrailOf(p.bandPoints);
  if (!p.bandName && !trail) return "还没读到这位玩家的策略";
  const head = `${p.bandName ?? p.band ?? "策略未读到"}${p.bandHp ? ` · 开局 ${p.bandHp} 生命` : ""}`;
  const desc = (p.bandDesc ?? "").replace(/\\n/g, "\n");
  // **策略会变**（道具换 / 追随者们每回合换指令）：变化点按回合列在悬停里，卡片上只画一句时间线
  const lines = [head];
  if (trail) lines.push(`变化：${trail}`);
  if (desc) lines.push(desc);
  return lines.join("\n");
}
/**
 * 某一回合行上的「策略（这一回合换的）」角标 —— 用户 2026-11-28：
 * 「游戏中有道具可以换策略，还有追随者们策略每回合都会换策略，对局记录中需要体现这一点。」
 * 只标**变化点**（第一项是初始策略，不重复标）。
 */
function recBandAt(p: RecPlayerView, round: number): RecBandView | null {
  return bandAtRoundOf(p, round);
}
function recBandAtTip(p: RecPlayerView, round: number): string {
  const hit = bandAtRoundOf(p, round);
  if (!hit) return "";
  const eff = hit.effectName ? `（效果【${hit.effectName}】）` : "";
  return `第 ${round} 回合起：策略换成「${hit.label}」${eff}`;
}
// ---- 真窗口接线（第 4 个窗口，见 `docs/adr/0037` §10）----
//
// 这个组件现在是**桌面上的两个真窗口**（ADR-0091）：实况窗（不抢焦点）与信息窗
// （普通可缩放）。窗口行为一律交给 Rust（`src-tauri/src/hud.rs`），这里只做两件事：
// 按分组画、给实况窗报高度。
/** 根元素（实况窗量的就是它的高度；信息窗按窗口尺寸铺满、内容自己滚） */
const rootEl = ref<HTMLElement | null>(null);
const unlisteners: UnlistenFn[] = [];

/**
 * 这个 webview 是哪一组（`docs/adr/0091`）：
 * - `hud` → `live`：实况窗（游戏状态 / 盟约 / 悬赏），固定 360 宽、高度跟内容；
 * - `hud-info` → `info`：信息窗（敌人图鉴 / 棋子图鉴 / 对局记录 / 内存转储），可自由缩放。
 *
 * 同一份组件、同一份数据，只按窗口 label 换「画哪几块」与「高度报给谁」—— 不复制代码。
 */
const GROUP: HudWindowGroup = (() => {
  try {
    return groupOfLabel(currentWindowLabel());
  } catch {
    return "info"; // 拿不到窗口（极端情况）：按信息窗那一面画
  }
})();
/** 这一窗是不是实况窗（只有它要把内容高度报给 Rust） */
const IS_LIVE = GROUP === "live";
/** OBS 浏览器源（ADR-0226）：玩家一律 `P#`（自己的昵称由趣味数据卡照常显示） */
const IS_OBS = isObsRuntime();

/** 这一块**画在这个窗口里**吗 */
function showsHere(id: HudComponentId): boolean {
  return showsIn(GROUP, id);
}

// ---- 信息窗的应用壳（`docs/adr/0092`）：应用栏 / 分段 Tab / 工具栏 ----
//
// 口径：「信息类 app」不是把方舟面板换一套配色，而是把**结构和交互**换掉 ——
// 一个窗口里用 Tab 分页、每页一个工具栏、筛选在顶部、详情不再用遮罩盖住列表。
// 搜索框 2026-12-06 拿掉了（用户：标题栏的搜索框去了，更多那个按钮展开）——每页只靠筛选条。
type InfoTab = "enemies" | "chess" | "records" | "dump";

/** Tab 台账：`devOnly` 的只在开发构建里出现（转储是排查用的，release 不留） */
const INFO_TABS: readonly { id: InfoTab; label: string; devOnly?: boolean }[] = [
  { id: "enemies", label: "敌人图鉴" },
  { id: "chess", label: "棋子图鉴" },
  { id: "records", label: "对局记录" },
  { id: "dump", label: "转储", devOnly: true },
];
const infoTabs = computed(() => INFO_TABS.filter((t) => !t.devOnly || DEV_BUILD));

const infoTab = ref<InfoTab>("enemies");

/**
 * 设置**浮窗**（用户 2026-12-09：「设置页不要单独一个 tab，搞个浮窗」）。
 *
 * 不占 Tab、也不另开窗口：齿轮点开是一张盖在正文上的浮卡，点卡外 / 右上 ✕ 收起；
 * 再点一次齿轮也收起。页里放哪几项还没定（用户会给清单），所以现在只有一句空态。
 */
const settingsOpen = ref(false);
function openSettings(): void {
  settingsOpen.value = !settingsOpen.value;
  // 开的时候顺手再问一次热键状态：登记是启动时在热键线程里做的，可能早于这里的第一次探询
  if (settingsOpen.value) void refreshHotkeyState();
}
/** 浮窗一关就停掉录制：否则下一次按键会被「录制中」吃进设置里 */
watch(settingsOpen, (open) => {
  if (!open) hotkeyCapturing.value = null;
});

// ---- OBS 浏览器源（ADR-0226）：设置页开关 / 端口 / 地址 / 运行状态 ----
const obsStatus = ref<ObsStatus | null>(null);
const obsError = ref<string | null>(null);
const obsBusy = ref(false);
const obsCopied = ref(false);
let obsPoll: number | null = null;
const obsUrl = computed(
  () => obsStatus.value?.url ?? `http://127.0.0.1:${config.obsPort ?? OBS_PORT_DEFAULT}/`,
);
const obsStateShort = computed(() => {
  if (obsError.value || obsStatus.value?.error) return "失败";
  if (!config.obsEnabled) return "已关闭";
  return obsStatus.value?.running ? "运行中" : "启动中";
});
const obsNotice = computed(() => obsError.value ?? obsStatus.value?.error ?? "");

async function refreshObsStatus(): Promise<void> {
  try {
    const s = await api.obsStatus();
    obsStatus.value = s;
    config.obsEnabled = s.enabled;
    config.obsPort = s.port;
  } catch {
    /* 老后端 / 预览：不显示这一组的状态 */
  }
}

async function patchObs(patch: { enabled?: boolean; port?: number }): Promise<boolean> {
  const enabled = patch.enabled ?? config.obsEnabled === true;
  const port = patch.port ?? config.obsPort ?? OBS_PORT_DEFAULT;
  obsBusy.value = true;
  obsError.value = null;
  try {
    const s = await api.setObs(enabled, port);
    obsStatus.value = s;
    config.obsEnabled = s.enabled;
    config.obsPort = s.port;
    return true;
  } catch (e) {
    obsError.value = errText(e);
    return false;
  } finally {
    obsBusy.value = false;
    // 监听是异步绑的：稍后再拉一次状态，让「启动中 → 运行中 / 失败」落下来
    window.setTimeout(() => void refreshObsStatus(), 400);
  }
}

async function toggleObsEnabled(e: Event): Promise<void> {
  const el = e.target as HTMLInputElement;
  const ok = await patchObs({ enabled: el.checked });
  if (!ok) el.checked = config.obsEnabled === true;
}

async function setObsPort(e: Event): Promise<void> {
  const el = e.target as HTMLInputElement;
  const v = Number(el.value);
  if (!Number.isInteger(v) || v < OBS_PORT_MIN || v > OBS_PORT_MAX) {
    obsError.value = `端口要在 ${OBS_PORT_MIN}~${OBS_PORT_MAX} 之间`;
    el.value = String(config.obsPort ?? OBS_PORT_DEFAULT);
    return;
  }
  const ok = await patchObs({ port: v });
  if (!ok) el.value = String(config.obsPort ?? OBS_PORT_DEFAULT);
}

async function copyObsUrl(): Promise<void> {
  const text = obsUrl.value;
  let ok = false;
  try {
    await navigator.clipboard.writeText(text);
    ok = true;
  } catch {
    // WebView 里偶尔没有 async clipboard 权限：退回复制 textarea
    const ta = document.createElement("textarea");
    ta.value = text;
    ta.style.position = "fixed";
    ta.style.opacity = "0";
    document.body.appendChild(ta);
    ta.select();
    try {
      ok = document.execCommand("copy");
    } catch {
      ok = false;
    } finally {
      ta.remove();
    }
  }
  if (!ok) {
    obsError.value = "复制失败";
    return;
  }
  obsCopied.value = true;
  window.setTimeout(() => (obsCopied.value = false), 1500);
}

// 设置页开着的时候每秒问一次：启停 / 绑端口的最终结果由服务端状态说话
watch(settingsOpen, (open) => {
  if (obsPoll !== null) {
    window.clearInterval(obsPoll);
    obsPoll = null;
  }
  if (!open) return;
  void refreshObsStatus();
  obsPoll = window.setInterval(() => void refreshObsStatus(), 1000);
});
/** 两个图鉴页共用的「网格 / 列表」，默认网格（用户 2026-12-05 定） */
const infoView = ref<"grid" | "list">("grid");

/**
 * 棋子图鉴的筛选（用户 2026-12-06）：等阶 + 核心盟约 + 附加盟约。筛选值由外壳持有，
 * `ChessDex` 只负责画（口径在 `src/chessDex.ts::filterChessRows`）。
 *
 * 三组都是**胶囊折叠**（收起也写着当前条件），组内多选 = **交集**（要同时具备），组间也是交集。
 * 等阶仍是单选（一枚干员最多两档，取交集只会得到空集），默认「全部」。
 *
 * 盟约选项**从数据生成**（`bonds` 台账），顺序沿用盟约页（`bondsInDisplayOrder`：核心 → 附加 → 特殊），
 * 所以不会冒出这一季没有的盟约（`CORE_BOND_IDS` 里的拉特兰本季就不在数据里）。
 * 附加组含 4 个特殊盟约（投资人 / 调和 / 协防干员 / 独行），**绝技除外**：本季 0 名干员，放进去只会是个空筛。
 */
const chessTier = ref(0);
const ROMAN_TIER = ["", "Ⅰ", "Ⅱ", "Ⅲ", "Ⅳ", "Ⅴ", "Ⅵ"] as const;
const chessRows = computed(() => groupChess(chessFile.value?.charChesses ?? []));
const chessCore = ref<string[]>([]);
const chessAdd = ref<string[]>([]);
const chessNoCore = ref(false);
/** 展开着的是哪一组 chips（同时只展一组；`null` = 都收着） */
const chessOpenGroup = ref<"tier" | "core" | "add" | null>(null);
/** 附加组里不参与筛选的盟约（绝技：0 名干员） */
const CHESS_ADD_SKIP = new Set(["suntShip"]);
interface BondOption {
  id: string;
  name: string;
}
const chessCoreOptions = computed<BondOption[]>(() =>
  bondsInDisplayOrder(bonds.value)
    .filter((b) => bondGroupOf(b) === "core")
    .map((b) => ({ id: b.bondId, name: b.name })),
);
const chessAddOptions = computed<BondOption[]>(() =>
  bondsInDisplayOrder(bonds.value)
    .filter((b) => bondGroupOf(b) !== "core" && !CHESS_ADD_SKIP.has(b.bondId))
    .map((b) => ({ id: b.bondId, name: b.name })),
);
const chessFilter = computed(() => ({
  tier: chessTier.value,
  cores: chessCore.value,
  adds: chessAdd.value,
  noCore: chessNoCore.value,
}));
const chessFiltered = computed(() => filterChessRows(chessRows.value, chessFilter.value));
const chessHasFilter = computed(
  () => chessTier.value !== 0 || chessCore.value.length > 0 || chessAdd.value.length > 0 || chessNoCore.value,
);
function togglePick(list: string[], id: string): string[] {
  return list.includes(id) ? list.filter((x) => x !== id) : [...list, id];
}
/**
 * 核心盟约多选取交集（用户 2026-12-06）。「无核心」不是一条可以叠加的条件，而是这一维的另一端：
 * 选了它就把具体阵营清掉，选具体阵营也会把「无核心」撤掉 —— 否则「无核心 ∩ 炎」永远是个空集。
 */
function pickChessCore(id: string) {
  chessNoCore.value = false;
  chessCore.value = togglePick(chessCore.value, id);
}
function toggleChessNoCore() {
  chessNoCore.value = !chessNoCore.value;
  if (chessNoCore.value) chessCore.value = [];
}
/** 胶囊上的文案：`核心盟约` → `核心 · 炎` → `核心 · 3`（收起也看得出当前条件） */
function pillText(prefix: string, picked: readonly string[]): string {
  if (!picked.length) return `${prefix}盟约`;
  return picked.length === 1 ? `${prefix} · ${picked[0]}` : `${prefix} · ${picked.length}`;
}
const chessCorePicked = computed(() => [
  ...chessCore.value.map((id) => chessCoreOptions.value.find((o) => o.id === id)?.name ?? id),
  ...(chessNoCore.value ? ["无核心"] : []),
]);
const chessAddPicked = computed(() =>
  chessAdd.value.map((id) => chessAddOptions.value.find((o) => o.id === id)?.name ?? id),
);
function clearChessFilter() {
  chessTier.value = 0;
  chessCore.value = [];
  chessAdd.value = [];
  chessNoCore.value = false;
  chessOpenGroup.value = null;
}

/** 敌人图鉴选中的类型（`ALL` / 某个 `type` / `BOSS`） */
const infoEnemyType = ref<string>("ALL");
// 筛选出来的类就是详情卡判「这一只属于哪一类」的口径（expandedRoster 只吃单个类型）
watch(infoEnemyType, (t) => {
  expandedType.value = t === "ALL" || t === "BOSS" ? null : t;
});

interface InfoEnemyTile {
  id: string;
  name: string;
  index: string;
  mine: boolean;
  boss: boolean;
  /** 特训类型短名（`飞行` / `元素` / `特异` …）；首领为空 —— 列表里 meta 那行用它 */
  typeShort: string;
  title: string;
}

/**
 * 敌人图鉴的平铺成员：按选中的类型取 `enemyInfoDict[type]`，`ALL` 就是全部类型的并集，
 * `BOSS` 走 `bossDexGroups`（数据里全部首领，本局那两只挂「本局」）。去重后按图鉴号排。
 */
const infoEnemyTiles = computed<InfoEnemyTile[]>(() => {
  const type = infoEnemyType.value;
  const out: InfoEnemyTile[] = [];
  if (type === "BOSS") {
    for (const g of bossDexGroups.value) {
      for (const b of g.list) {
        out.push({
          id: b.enemyId,
          name: b.name,
          index: b.index,
          mine: b.mine,
          boss: true,
          typeShort: "",
          title: b.title,
        });
      }
    }
  } else {
    // 按**类型对象**遍历（不是只拿 type 字符串）：列表里 meta 要写「飞行 / 元素 / …」这种特训类型短名
    const opts = type === "ALL" ? dexTypes.value : dexTypes.value.filter((o) => o.type === type);
    for (const o of opts) {
      for (const id of acEnemies.value?.enemyInfoDict?.[o.type] ?? []) {
        const name = nameOf(id);
        const index = indexOf(id);
        out.push({
          id,
          name,
          index,
          mine: false,
          boss: false,
          typeShort: o.short,
          title: `${name}${o.short ? `（${o.short}）` : ""}${index ? ` · ${index}` : ""}`,
        });
      }
    }
  }
  const seen = new Set<string>();
  const uniq = out.filter((e) => (seen.has(e.id) ? false : (seen.add(e.id), true)));
  return uniq.sort((a, b) => compareEnemyIndex(a.index, b.index));
});

/**
 * 「敌人」页列表的分组：**首领按「最终领袖 / 隐秘核心」分两段**（用户 2026-12-07：
 * 「首领里的普通 boss 和隐秘核心的分组怎么没了」）；其它类型只有一个无标题段，不额外占高度。
 */
const infoEnemySections = computed<
  { key: string; title: string; hidden: boolean; list: InfoEnemyTile[] }[]
>(() => {
  const tiles = infoEnemyTiles.value;
  if (infoEnemyType.value !== "BOSS") return [{ key: "all", title: "", hidden: false, list: tiles }];
  return bossDexGroups.value
    .map((g) => ({
      key: g.key,
      title: g.title,
      hidden: g.key === "hidden",
      list: tiles.filter((e) => g.list.some((b) => b.enemyId === e.id)),
    }))
    .filter((sec) => sec.list.length > 0);
});

/** 这一回合漏了几只：明细（自战漏 + 联防流水已合并）与掉血取大（ADR-0157） */
function recLeakOfRound(p: RecPlayerView, round: number): number {
  const detail = p.escaped
    .filter((e) => e.round === round)
    .reduce((n, e) => n + (e.missing ?? e.count), 0);
  const lost = p.rounds.find((r) => r.round === round)?.hpLost ?? 0;
  return Math.max(detail, lost);
}

/** 回合表「漏」格的悬停：漏多少只 / 掉了多少血（「现在」那一行不写） */
function recLeakTip(p: RecPlayerView, r: RecRoundView): string {
  if (!r.round) return "";
  const leak = recLeakOfRound(p, r.round);
  return `第 ${r.round} 回合漏 ${leak} 只${r.hpLost ? `，掉血 ${r.hpLost} 点` : ""}`;
}

/** 回合表「兜」格的悬停：实际兜 / 参与兜（ADR-0218） */
function recCoverTip(r: RecRoundView): string {
  return r.cover ? `第 ${r.round} 回合实际兜 ${r.cover.actual} 只，参与兜 ${r.cover.part} 只` : "";
}

/** 展开着的回合（表里点一行展开布阵） */
const recOpenRound = ref<number | null>(null);
function toggleRecRound(round: number) {
  recOpenRound.value = recOpenRound.value === round ? null : round;
}

/** 上报一次实况窗的内容高度（逻辑像素）。2px 死区：挡住亚像素抖动导致的来回 `set_size` */
let lastReportedH = 0;
function syncHeight() {
  // 信息窗是普通可缩放窗口（ADR-0091 §5）：尺寸由用户拖，前端不报高度
  if (!IS_LIVE) return;
  const el = rootEl.value;
  // 数据还没加载完时先不报：这一帧只有一行「加载中…」，会把窗口压成一条
  if (!el || !loaded.value) return;
  let h = Math.ceil(el.getBoundingClientRect().height);
  // 详情卡是 `position: fixed` 的窗口级遮罩：它**不撑**根元素，于是窗口还是看板那么高，
  // 卡里的路线被挤进一个小滚动区（首领那枚是从不展开的看板上点开的，一定撞上这件事）。
  // 量它「本该有多高」：`max-height: 100%` 会把 flex 子项压扁（`scrollHeight` 也跟着变矮），
  // 所以临时放开这个上限量一次，同一帧内还原 —— 不会闪。
  const card = el.querySelector<HTMLElement>(".detail-card");
  if (card) {
    const prev = card.style.maxHeight;
    card.style.maxHeight = "none";
    const natural = card.getBoundingClientRect().height;
    card.style.maxHeight = prev;
    h = Math.max(h, Math.ceil(natural) + 24);
  }
  if (h < 1 || Math.abs(h - lastReportedH) < 2) return;
  lastReportedH = h;
  void api.resizeHud(h).catch(() => {
    /* 浏览器预览里没有真窗口，忽略 */
  });
}

// 详情卡是窗口级（`fixed`）遮罩：它开合**不撑**根元素，ResizeObserver 不会响，所以自己补量一次
// （首领那枚就是从没展开的看板上点开的 —— 不补量的话卡里的路线被挤进一个小滚动区）。
watch(detailId, () => void nextTick(syncHeight));

/**
 * 两个窗口的可见性状态（Rust `hud_state`，ADR-0099）。
 *
 * 应用栏那两枚按钮画的就是它：`hud` = 实况窗的**用户意图**（实际可见还要游戏在前台），
 * `最小化` = 把信息窗藏进托盘。Rust 每次变化广播一条 `hud-state`，这里整份替换。
 */
const winState = ref<HudState | null>(null);

/** `hud` 那枚开关现在算开还是关（意图，不是「此刻看得见」） */
const liveWanted = computed(() => winState.value?.liveWanted ?? true);
/** 意图开着但实况窗没显示 = 游戏不在前台，自动藏了 */
const liveWaiting = computed(() => liveWanted.value && !(winState.value?.visible ?? false));

const hudBtnTitle = computed(() => {
  const s = winState.value;
  if (!s) return "hud：实况窗显示 / 隐藏";
  if (!s.liveWanted) return "hud：关（点一下显示；离开游戏时会自动隐藏）";
  if (s.visible) return "hud：显示中（点一下关掉；离开游戏时会自动隐藏）";
  if (!s.gameRunning) return "hud：开，但游戏没开，暂时不显示";
  return "hud：开，但前台是别的程序，暂时不显示";
});

/** 从 Rust 读一次窗口状态（两窗可见性 / 实况窗意图 / 游戏前台）。热键、托盘、按钮都从这儿对齐。 */
async function refreshWindowState() {
  try {
    winState.value = await api.hudState();
  } catch {
    // 老后端 / 预览：忽略
  }
}

/** 应用栏 `hud` 按钮：改实况窗的意图（自动隐藏不覆盖它） */
function toggleLiveWanted() {
  void api
    .setLive(!liveWanted.value)
    .then((s) => (winState.value = s))
    .catch(() => {
      /* 预览 / 老后端：忽略 */
    });
}

/** 应用栏「最小化」：藏信息窗，回来的路是托盘左键 / `Ctrl+Alt+H` */
function hideToTray() {
  void api
    .hideInfo()
    .then((s) => (winState.value = s))
    .catch(() => {
      /* 预览 / 老后端：忽略 */
    });
}

/**
 * 拖动窗口（ADR-0100）：`pointerdown` 就把这一下交给 Rust（它按光标位移 `SetWindowPos`），
 * `pointerup` 收尾。点按钮 / 输入框不拖（那些控件自己要用鼠标）。
 *
 * 用指针捕获而不是 `mousedown`：窗口一直跟着光标跑到屏外也得收得到那个 `pointerup`。
 */
function dragWindow(label: "hud" | "hud-info", e: PointerEvent) {
  if (e.button !== 0) return;
  const t = e.target as Element | null;
  if (t?.closest("button, a, input, select, textarea")) return;
  (e.currentTarget as HTMLElement | null)?.setPointerCapture?.(e.pointerId);
  void api.dragWindow(label).catch(() => {
    /* 预览里没有真窗口：忽略 */
  });
}

/** 松手 / 丢捕获：告诉 Rust 别再跟了 */
function endDrag() {
  void api.dragEnd().catch(() => {
    /* 预览里没有真窗口：忽略 */
  });
}

/** 信息窗应用栏的拖动 */
function dragInfo(e: PointerEvent) {
  dragWindow("hud-info", e);
}

/** 实况窗首卡块头（以及加载中 / 失败那一行）的拖动 */
function dragLive(e: PointerEvent) {
  dragWindow("hud", e);
}


/** 错误文案：Tauri 的 `invoke` 抛字符串，浏览器预览抛 Error，两种都别把 "Error: " 露给用户 */
function errText(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}


/**
 * 信息窗退出按钮的默认行为（ADR-0235）：缺省 / 缺失 = 二次确认，只有显式 false 才直接退出。
 */
const infoExitConfirm = computed(() => config.infoExitConfirm !== false);
/** 二次确认卡现在开着没有（浮在整窗之上，不是原生 confirm） */
const exitConfirmOpen = ref(false);

/** 退出 HUD（信息窗应用栏的 ✕）：默认先开确认卡；确认卡里的「退出」才真的 `close_hud` */
function closeHud(): void {
  if (infoExitConfirm.value) {
    exitConfirmOpen.value = true;
    return;
  }
  confirmExitHud();
}

/** 确认卡里的「退出」：调 `close_hud`（`app.exit(0)`），不是隐藏 */
function confirmExitHud(): void {
  exitConfirmOpen.value = false;
  void api.closeHud();
}

/** 确认卡里的「取消」/ 点卡外 / Esc：只收确认卡 */
function cancelExitHud(): void {
  exitConfirmOpen.value = false;
}

/** 设置页「退出按钮」两档（ADR-0235）：写配置并整份存盘 */
function setInfoExitConfirm(confirm: boolean): void {
  config.infoExitConfirm = confirm;
  exitConfirmOpen.value = false;
  void saveConfig();
}

// ---- 伤害统计的图表悬停（ADR-0220 / ADR-0221）：记录页与实况输出卡共用 ----
// 原生 title 画不了图表；换成 fixed 定位的卡片，位置按被悬停的行算、再夹进窗口。
// 卡片 pointer-events:none，指针不会「进到卡里」；滚动 / 换页 / 缩放窗口就收起。
interface DmgTipState {
  row: DmgTipData;
  round: number;
  /** 这一行是不是「对领袖」（记录页 / 实况首领回合）；决定来源标签 */
  boss: boolean;
  /** 「占我方」/「占本场」/「占我方对领袖」——记录页与实况卡各自的旧口径 */
  shareLabel: string;
  anchorLeft: number;
  anchorTop: number;
  anchorBottom: number;
  left: number;
  top: number;
  ready: boolean;
}
const dmgTip = ref<DmgTipState | null>(null);
const dmgTipEl = ref<HTMLElement | null>(null);

function hideDmgTip() {
  dmgTip.value = null;
}

/** 没有伤害构成的行（榜单前三 / 旧存档）不画图表，继续走原来的 title 文本。 */
function showDmgTip(
  ev: PointerEvent | FocusEvent,
  row: DmgTipData,
  round: number,
  boss: boolean,
  shareLabel: string,
) {
  if (!row.dmgSlices.length) {
    hideDmgTip();
    return;
  }
  const el = ev.currentTarget as HTMLElement | null;
  if (!el) return;
  const r = el.getBoundingClientRect();
  dmgTip.value = {
    row,
    round,
    boss,
    shareLabel,
    anchorLeft: r.left,
    anchorTop: r.top,
    anchorBottom: r.bottom,
    left: 0,
    top: 0,
    ready: false,
  };
  void nextTick(positionDmgTip);
}

function positionDmgTip() {
  const tip = dmgTip.value;
  const el = dmgTipEl.value;
  if (!tip || !el) return;
  const gap = 6;
  const margin = 8;
  const w = el.offsetWidth;
  const h = el.offsetHeight;
  const vw = window.innerWidth;
  const vh = window.innerHeight;
  const left = Math.max(margin, Math.min(tip.anchorLeft, vw - w - margin));
  let top = tip.anchorBottom + gap;
  if (top + h > vh - margin) {
    const above = tip.anchorTop - h - gap;
    top = above >= margin ? above : Math.max(margin, vh - h - margin);
  }
  dmgTip.value = { ...tip, left, top, ready: true };
}

/** 单次最高在卡里也留一个破折号；值本身沿用旧口径（只显示 >0.5）。 */
function dmgPeakText(v?: number): string {
  return v && Number.isFinite(v) && v > 0.5 ? Math.round(v).toLocaleString("en-US") : "—";
}

watch([infoTab, recView, histFile], hideDmgTip);


onMounted(async () => {
  void refreshWindowState();
  // 倒计时每秒重算一次（Rust 只在数据变化时推，秒数得自己走）
  const tick = window.setInterval(() => (nowMs.value = Date.now()), 1000);
  unlisteners.push(() => window.clearInterval(tick));
  unlisteners.push(
    // 每次打开都问一次：热键可能这次才注册上 / 才被别的程序抢走
    await listen("hud-opened", () => {
      void refreshWindowState();
      // 出怪识别只在**HUD 打开**时才该跑：这个 webview 是建窗时就挂载的，
      // 挂载时直接开等于「助手一起来就去读 2 GB 游戏内存」（用户可能几小时不看 HUD）。
      // 真正开扫描的是 Rust（`hud.rs::show_info`），这里只把状态拉一次对齐。
      void syncLive();
      // 抓包也在这里再开一次：重新打开 HUD 时上一轮可能已经停了，而 `300` 不会重发。
      void startNet();
    }),
    // 两窗可见性 / 实况窗意图 / 游戏前台变了：Rust 广播整份状态（ADR-0099）
    await listen<HudState>("hud-state", (e) => {
      if (!e.payload) return;
      winState.value = e.payload;
    }),
    // 两个窗口都听同一条广播、整份替换。不做增量合并：补丁没有版本号，乱序时会把状态拼错。
    await listen<HudRun>("hud-run", (e) => {
      if (!e.payload) return;
      run.value = {
        ...emptyHudRun(),
        ...e.payload,
        round: clampRound(e.payload.round),
      };
    }),
    // 出怪识别（ADR-0042）：Rust 侧换局 / 回合变化都会整份推过来，两个窗口都听
    await listen<LiveRounds>("rounds-update", (e) => {
      if (e.payload) live.value = e.payload;
    }),
    // 棋子图鉴：任何窗口改了某名干员的额外加成档位，都广播给所有窗口（ADR-0089）
    await listen<Record<string, number>>("chess-bonus", (e) => {
      if (e.payload && typeof e.payload === "object") config.chessBonus = e.payload;
    }),
    // 实况窗卡片布局（ADR-0143）：设置页在信息窗里改，实况窗靠这条广播跟上
    // （宽度走 Rust 的窗口重摆，这里只同步 `config` 副本 —— 显隐与默认折叠都读它）
    await listen<{ width: number | null; cards: Record<string, { on?: boolean; folded?: boolean }> | null }>(
      "live-layout",
      (e) => {
        config.liveWidth = e.payload?.width ?? null;
        config.liveCards = e.payload?.cards ?? null;
      },
    ),
    // 实况窗外观（ADR-0236）：信息窗设置页写完由 Rust 广播过来，实况窗只更新自己 config 副本。
    // 信息窗是写入方（已经先改了本地那一份）：回声不能倒灌，覆盖它更晚的本地修改。
    await listen<LiveAppearance | null>("live-appearance", (e) => {
      if (IS_LIVE && !IS_OBS) config.liveAppearance = e.payload ?? null;
    }),
    // 全局热键（ADR-0144）：两条热键改完由 Rust 重登记；这里是「登记上了没有」与配置副本
    await listen<{ toggle: boolean; shot: boolean }>("hotkey-state", (e) => {
      if (e.payload) hotkeyStatus.value = e.payload;
    }),
    await listen<{ toggle?: HotkeySpec | null; shot?: HotkeySpec | null }>("hotkeys", (e) => {
      if (e.payload) config.hotkeys = e.payload;
    }),
    // 截图键（`Ctrl+Alt+S`，ADR-0124）：只有信息窗接 —— 两个窗口都在跑同一份代码，别存两张
    await listen("shot-request", () => {
      api.logMark(`[shot] shot-request（${GROUP}）`);
      if (GROUP === "info") void takeShot();
    }),
  );
  // 先拉一次识别状态的快照（之后全听 `rounds-update`）。**不在这里开扫描** ——
  // 开 / 停由 Rust 跟着 HUD 的可见性做（`hud.rs::show_hud` / `hide_hud`），因为
  // 两个窗口都是建窗时就挂载的，前端一挂载就开等于「还没打开 HUD 就去读 2 GB 游戏内存」。
  void syncLive();
  // 网络旁路（ADR-0059）：**打开 HUD 就开抓**。抓包本身很轻（只收本机包、不碰游戏进程），
  // 而 `300` 只在进局 / 重连那一刻发一次 —— 错过就整局没有本局身份（ADR-0059），
  // 而且它现在是**内存扫描的开关依据**（ADR-0060：抓到 `300` 才开扫）。
  // 两个窗口都会调，Rust 侧幂等（已经在跑就只清掉上一份）。
  void startNet();
  const netTick = window.setInterval(() => void syncNet(), 2000);
  unlisteners.push(() => window.clearInterval(netTick));
  // 相机读数轮询（ADR-0139）：转储页的 `▌机位` 段与机位行要跟着游戏走，不能只在点按钮时才更新。
  // 只读取值、不记位姿 —— 「教一次」仍然只在点「关 / 开 / 战」那一下发生。
  const camTick = window.setInterval(() => void refreshCameraState(), CAM_POLL_MS);
  unlisteners.push(() => window.clearInterval(camTick));
  void refreshCameraState();
  // 四维采样线程由 Rust 在 setup 里自动起（仅 debug 构建，写 enemy-stats；ADR-0058 §11 / ADR-0243）；
  // 前端不再 start/stop —— 两个窗口各调一次 stop 会把整锅停掉，且采样与上屏无关。
  // 读数上不上屏也跟它无关：现在只在「对不上」时写 app.log（ADR-0101）。
  //
  // 数据挂载即读：只剩两个渲染进程（ADR-0091 §7），「浮窗第一次显示才加载」那套懒加载不再需要。
  void loadData();
  // 设置浮窗里的热键状态与版本信息（ADR-0144）：只有信息窗有那一页
  if (GROUP === "info") {
    document.addEventListener("keydown", onHotkeyKeydown, true);
    unlisteners.push(() => document.removeEventListener("keydown", onHotkeyKeydown, true));
    // 退出确认卡开着时 Esc = 取消（只在信息窗上有这张卡，ADR-0235）
    const onExitConfirmKey = (e: KeyboardEvent): void => {
      if (!exitConfirmOpen.value || e.key !== "Escape") return;
      e.preventDefault();
      cancelExitHud();
    };
    document.addEventListener("keydown", onExitConfirmKey);
    unlisteners.push(() => document.removeEventListener("keydown", onExitConfirmKey));
    window.addEventListener("resize", hideDmgTip);
    window.addEventListener("scroll", hideDmgTip, true);
    unlisteners.push(() => {
      window.removeEventListener("resize", hideDmgTip);
      window.removeEventListener("scroll", hideDmgTip, true);
    });
    void refreshHotkeyState();
    void loadVersions();
  }
  // 只有实况窗量高度；信息窗是固定尺寸的可缩放窗口，`syncHeight` 自己会跳过它
  const ro = new ResizeObserver(() => syncHeight());
  if (rootEl.value) ro.observe(rootEl.value);
  unlisteners.push(() => ro.disconnect());
});

onUnmounted(() => {
  unlisteners.forEach((fn) => fn());
  if (obsPoll !== null) window.clearInterval(obsPoll);
});

// 数据到位那一帧内容高度会变（「加载中…」→ 整块看板），补报一次；ResizeObserver 也会触发，这里是兜底
watch(loaded, () => void nextTick(syncHeight));


/**
 * 数据只读一次，**两个窗口都是挂载即读**（ADR-0091 §7 之后只剩两个渲染进程，
 * 原先「浮窗第一次显示才加载」那套懒加载不再需要）。
 */
let loadStarted = false;
async function loadData() {
  if (loadStarted) return;
  loadStarted = true;
  try {
    await initConfig();
    // 存下来的回合要夹回 1–15（手改过配置 / 赛季换了回合数时，别停在一张没有数据的棋盘上），
    // 旧配置里残留的 `roundMarks` 由 `normalizeHudRun` 丢掉（ADR-0046）
    if (config.hudRun) run.value = normalizeHudRun(config.hudRun);
    model.value = buildMapModel(await dataApi.levels());
    acEnemies.value = await dataApi.autochessEnemies();
    bonds.value = (await dataApi.bonds()).bonds ?? [];
    motions.value = (await dataApi.autochessEnemyMotion()).entries ?? {};
    // 悬赏载荷是「抓包给的 unitId → 卡面」的查表（57 KB），拿不到就只是候选卡画不出名字，不影响记录板
    // 对局记录要用的两张表（棋子 → 干员 / 阶数；策略 → 名字 / 生命）。拿不到就只写 id，
    // 记录块本身照常能用（与 `hudRecords.ts` 的「缺数据就说缺」同一个口径）。
    chessFile.value = await dataApi.chesses().catch(() => null);
    // 干员花名册（109 KB）：自选（DIY）棋子的干员可能不在棋子池里，名字要从这张全量表查（ADR-0115）
    rosterFile.value = await dataApi.operators().catch(() => null);
    garrisonsFile.value = await dataApi.garrisons().catch(() => null);
    bandsFile.value = await dataApi.bands().catch(() => null);
    // 策略**效果**全表（74 条）：`skillId` 是效果 id，独立 `BAND_SKILL`（「不稳定要素」这类）
    // 只在它里面有名字 —— 拿不到就退回策略表 / 裸 id（ADR-0047）
    bandEffectsFile.value = await dataApi.bandEffects().catch(() => null);
    // 悬赏载荷是「抓包给的 unitId → 卡面」的查表（57 KB），拿不到就只是候选卡画不出名字，不影响记录板
    bounties.value = await dataApi.autochessBounties().catch(() => null);
    // 机变档位 / 非悬赏奖励文案（35 KB）：拿不到就退回代号，记录板照常能用（ADR-0068）
    choiceEffects.value = await dataApi.autochessChoiceEffects().catch(() => null);
    try {
      stages.value = await dataApi.autochessStageImages();
      stageSigs.value = await dataApi.autochessStageSignatures();
    } catch {
      // 战场图 / 签名拿不到只影响「路线叠在实机图上」和「识别时顺带认战场」，退回网格画法
    }
    try {
      enemyFile.value = await dataApi.enemies();
      // 39 KB，比 enemies.json（2.9 MB）便宜得多；详情卡的能力 / 描述要靠它才不只是纯文本
      constants.value = await dataApi.gameConstants();
      // 客户端图标台账（40 个小图，见 scripts/gen_autochess_ui_icons.py）；失败也不影响记录板
      await loadHudIcons();
      // 盟约字形的逐张微调（视觉重量不一致，见 scripts/gen_bond_glyph_page.mjs 的说明）
      await loadBondGlyphs();
    } catch {
      // 敌人图鉴拿不到只影响「小图标 → 详情」与首领名（退回 id），不影响记录板
    }
  } catch (e) {
    loadError.value = String(e);
  } finally {
    // 赛季闸（ADR-0187）：HUD 可能是**这一局开打之后**才打开的 —— 那时快照里已经是
    // `mismatch`，`watch` 不会再触发一次，所以表加载完再补一次降级。
    if (seasonMismatch.value) degradeSeasonTables();
    loaded.value = true;
  }
  // 另一个窗口可能正好在这次挂载前记了一格：拉一次**权威快照**（Rust 内存里那份）兜底，
  // 之后全听 `hud-run` 广播。
  const snap = await api.hudRunSnapshot().catch(() => null);
  if (snap) run.value = normalizeHudRun(snap);
  // 实况窗手报一次高度：`ResizeObserver` 的回调在下一帧才来，而窗口此刻已经显示出来了。
  // 信息窗在 `syncHeight` 里直接返回（尺寸由用户拖，ADR-0091 §5）。
  syncHeight();
}

// ---- 数据派生 ----
const rounds = computed(() => model.value?.rounds ?? []);
/**
 * 本局模式：**内存里那份**（`SceneGameData.modeId`，匹配成功就有）优先，读不到才退回兜底常量。
 *
 * 它决定四件事：标题栏的模式名、当前回合取哪张关卡、四维加成（`enemyScaleOf` / `dataScaleOf`）、
 * 首领血量（`bloodDataDict[modeId]`）。所以「读到就用」比写死重要 —— 单人 / 险境 / 绝境都靠它。
 */
const modeId = computed(
  () => netScene.value?.modeId || live.value?.scene?.modeId || FALLBACK_MODE_ID,
);
const modeLabel = computed(() => modeLabelOf(modeId.value));
/** 模式徽章（红王冠 = 绝境）；没有对应图时是 null，模板那边只写文字 */

/**
 * 当前回合的关卡（提供棋盘 + 出怪 + 路线）。
 *
 * 普通回合每个模式只有一张；**首领关（14/15）有多张候选**，而每张 `h07_XX` / `h08_XX` 只对应
 * 一个首领 —— 本局首领是开局确定的，地图因此也跟着它（内核 `mapModel.levelForRound`）。
 */
/**
 * 某一回合该用哪张关卡（普通回合每模式一张；首领关 14/15 按本局首领挑，见 `mapModel.levelForRound`）。
 *
 * 抽成函数是因为**覆盖值跟着关卡走**（ADR-0205）：内存读数那个回合可能不是记录板选中的回合，
 * 那边要算「那一回合的关卡」，不能永远拿 `run.round` 的那张。
 */
function levelAtRound(round: number): MapLevel | null {
  return levelForRound(rounds.value, modeId.value, round, run.value.bossId);
}

const roundLevel = computed<MapLevel | null>(() => levelAtRound(run.value.round));
/** 这张图的短名（`h07_04` / `04`）：首领关要说清是哪张图，否则看不出地图有没有跟着首领换 */
const stageLabel = computed(() => stageShortId(roundLevel.value));

/** 该回合登记的首领（`boss_n`）；普通回合是 null */
const roundBossId = computed<string | null>(() => {
  const l = roundLevel.value;
  const app = l?.appearances.find((a) => a.mode === modeId.value);
  return app?.bossIds?.[0] ?? null;
});

/**
 * 这一回合敌人数值的加成（`src/autochessScale.ts`；HUD 固定同盟·终极）。
 *
 * 用户 2026-11-23：「hud 的敌人信息目前都是基础数值，在卫戍协议中应该是根据模式（终极、绝境等）、
 * 回合数有相应加成的，改为显示加成后的实际数值」。加成表只有**攻击力 / 生命值**两行 —— 防御力与
 * 法术抗性照旧是图鉴值（表里没有这两行，不替游戏补）。
 *
 * **数据优先**：活动表的 `difficultyFactorInfo` / `modeFactorInfo`（上一季有具体值：难度 1.0/1.6/1.7/1.7
 * × 模式 1.25，不分回合）只要还有值就用它；本季这两个字段是空的，才退回 PRTS 的逐回合表。
 */
const roundScale = computed(() => scaleAtRound(run.value.round));

/**
 * 某一回合的加成（数据表优先；本季那两个字段是空的，才退回 PRTS 的逐回合表）。
 *
 * 做成函数而不只是 `roundScale`：悬赏块里头一段说的是**内存里正在打的那一回合**，
 * 用户把记录板翻到别的回合看成员时，那几只的四维不该跟着翻过去（ADR-0057）。
 */
function scaleAtRound(round: number) {
  const fromData = dataScaleOf(modeId.value, {
    difficultyFactorInfo: acEnemies.value?.difficultyFactorInfo,
    modeFactorInfo: acEnemies.value?.modeFactorInfo,
  });
  return fromData ?? enemyScaleOf(modeId.value, round);
}

/**
 * 某一回合、某只敌人的**关卡覆盖值**（ADR-0205，表在 `src/enemyOverrides.ts`）。
 *
 * 卫戍在关卡层改过几只的四维（`h07_08` 把队长生命覆盖成 24000、数值模板关卡把萨卡兹子裔攻击
 * 下调到 900 等）；覆盖值是**白值**，要乘的仍是回合倍率。卡面与详情卡都按这一份算，
 * 与 `[enemy-stat]` 的对表共用，免得两边各算一套。
 */
function overrideAt(enemyId: string, round: number): EnemyOverride | null {
  return enemyOverrideOf(enemyId, levelAtRound(round)?.levelId ?? null);
}

/**
 * 四维悬停里「白值那一段」：有覆盖时写覆盖值 + 来源，没有就是图鉴值（ADR-0205）。
 *
 * 例：`覆盖 生命 24000（关卡 h07_08；图鉴 10000）` / `图鉴 800`。
 */
function baseStatText(
  lv: { maxHp: number; atk: number; def: number; magicResistance: number },
  field: "hp" | "atk" | "def" | "res",
  label: string,
  override: EnemyOverride | null,
): string {
  const base =
    field === "hp" ? lv.maxHp : field === "atk" ? lv.atk : field === "def" ? lv.def : lv.magicResistance;
  const ov = override?.stats[field];
  if (override && ov !== undefined) {
    return `覆盖 ${label} ${ov}（${overrideSourceText(override)}；图鉴 ${Math.round(base)}）`;
  }
  return `图鉴 ${Math.round(base)}`;
}

/**
 * 悬赏卡上的**四维**（加成后；悬停给白值与倍数）。
 *
 * 两张卡共用这一份：① 「本回合」那几只（内存 `effectEnemies`，ADR-0057）、
 * ② 识别出来的候选卡（ADR-0040）。同一只怪在两处显示成不同的数是最难查的那种错。
 *
 * 卡面写的是**简化值**（`2.32w`，`autochessScale.compactStat`）：三列里五位数的生命放不下；
 * 精确值缀在悬停末尾，免得「2.32w」变成一个查不到原数的数。
 *
 * 白值先吃**关卡覆盖**（ADR-0205）：悬赏怪的覆盖跟着**算数那一回合的关卡**走，
 * 所以 `round` 要传进来（本回合 / 内存那回合各传各的），不能拿 `run.round` 一刀切。
 */
function bountyStatsOf(enemyId: string, sc: ReturnType<typeof scaleAtRound>, round: number) {
  const lv = enemyFile.value?.enemies?.[enemyId]?.levels?.[0];
  const over = overrideAt(enemyId, round);
  const st = scaledStats(lv, sc, over?.stats ?? null);
  // 卡上只写**四维**（用户 2026-11-23：「我要的数值是生命攻击防御法抗这基础四维，
  // 不要金币数，和几只这些游戏里有的东西」）—— 金币 / 只数 / 场次卡上本来就是游戏给的，
  // HUD 再抄一遍没有信息增量；四维才是「这一局要不要打它」的依据。
  // 2026-11-23 起四维是**加成后**的值（模式 × 回合，`autochessScale`），悬停给白值；
  // 加成来自实测表（ADR-0041 §11）→ 悬停里带上「实测 / 估算」口径。
  const cell = (k: string, exact: number | null, tip: string) => ({
    k,
    v: exact === null ? "—" : compactStat(exact),
    // 缩过的数把原值补在悬停里（`2.32w` → `= 23166`）
    tip: exact === null || compactStat(exact) === String(exact) ? tip : `${tip} = ${exact}`,
  });
  return [
    cell(
      "生命",
      st ? st.hp : null,
      lv ? `${baseStatText(lv, "hp", "生命", over)} × ${fmtMul(sc?.hp ?? 1)} · ${scaleSourceLabel(sc)}` : "",
    ),
    cell(
      "攻击",
      st ? st.atk : null,
      lv ? `${baseStatText(lv, "atk", "攻击", over)} × ${fmtMul(sc?.atk ?? 1)} · ${scaleSourceLabel(sc)}` : "",
    ),
    cell("防御", st ? st.def : null, lv ? `${baseStatText(lv, "def", "防御", over)}（模式/回合加成表里没有防御）` : ""),
    cell(
      "法抗",
      st ? st.res : null,
      lv ? `${baseStatText(lv, "res", "法抗", over)}（模式/回合加成表里没有法抗）` : "",
    ),
  ];
}

/** 悬赏候选（识别到的 6 张，ADR-0040）：一张卡 = 头像 + 名字 + 数值。
 *
 * **路线不在这里写**（用户 2026-11-23：「地面敌人的路线就不要了。飞行敌人，点击显示路线」）：
 * 点卡片就是打开那个敌人的详情卡（`openDetail`），飞行敌人的路线本就在详情卡里画
 * （ADR-0037 §6d 的「悬赏 · 飞行 · 路线 N」那一行）；地面那些没有路线可看，连一行字都不留。
 *
 * 金币 / 场次 / 只数都来自载荷；机动查图鉴 level 0 的 `motion`（卡名写着「飞行」的不一定是空中）。
 */
const bountyOffer = computed(() =>
  bountyEntriesOf(bounties.value, run.value.bountyKeys).map((entry) => ({
    entry,
    fly: flyOf(entry.enemyId),
    stats: bountyStatsOf(entry.enemyId, roundScale.value, run.value.round),
    override: overrideAt(entry.enemyId, run.value.round),
  })),
);

/** 内存里**当前这一回合**的悬赏现场（`live.bounty`；没进对局 / 没读到 = null）。ADR-0057 */
const liveBounty = computed(() => live.value?.bounty ?? null);

// `net` / `netScene` 声明在记录块那边（`chessResolver` 先用到它，见 ADR-0115 / ADR-0211 那条注释）

/**
 * 机变 / 悬赏决策的候选（`302` 的 `specialPreparation`，ADR-0061）。
 *
 * **这是悬赏候选的唯一来源**（用户 2026-11-28：「不用 ocr 兜底，hud 中尽量不要再用 ocr」）：
 * `unitId` 直接查 `autochess_bounties.json`，和以前 OCR 认出来的那张表是同一份。
 *
 * ⚠️ 必须声明在这里（`bountyWin` 之前）：下面几条悬赏 computed 会读它，而 `[bounty-ui]`
 * 诊断的 `watch` 在 setup 阶段就会先求一次初值 —— 声明放在后面（「网络旁路」那一节）时，
 * 2026-11-30 23:39 一启动七个窗口全挂 `Cannot access 'netBounty' before initialization`。
 */
const netBounty = computed(() => net.value?.bounty ?? null);

/**
 * 内存说的「第几回合」。
 *
 * 与记录板选的回合（`run.round`）**分开**：`live.bounty` 是**正在打**这一回合的服务端状态，
 * 用户把记录板翻到别的回合看成员时，它不会跟着变 —— 拿 `run.round` 去配它就会张冠李戴。
 */
const bountyRoundNow = computed(() => live.value?.status?.round ?? 0);

/**
 * 这一档悬赏的**时效窗口**（用户 2026-11-29）：
 *
 * > 「过了悬赏选择回合，自动隐藏悬赏选项；过了悬赏怪出的回合，清空其状态。」
 *
 * - **选择回合** = 抓包 `302.specialPreparation` 里的 `round`（本季 R3 / R9 / R11）。选项只在
 *   这一回合有意义 —— 回合过了就选不了了，那 6 张卡不该继续占着看板。
 * - **最后一场** = 选择回合起、载荷说的「加几场」（`bountyLastRound`：R3 → R4，R9 / R11 → 本回合）。
 *   最后一场过了，这一档就收尾了：选卡记录、额外怪、候选一起清掉。
 *
 * `now` 用**内存读到的当前回合**（`bountyRoundNow`），不是记录板选中的回合 —— 用户翻旧回合看成员时
 * 不该把悬赏块翻回去。
 *
 * **读不到当前回合（`now = 0`）时不能按「没回合就不判」放过**：`bounty.json` 在结算后还会留一阵
 * （采集端要等 45 s 静默才删，RST 重连时甚至不删），那样窗口会重新打开、把上一档的 6 张卡
 * 又填回来 —— 2026-11-29 17:12 实机：比赛里 R12 已经清掉、落盘时 `bountyKeys` 是空的，
 * 两分钟后 `config.json` 里又出现 R11 那 6 个键。
 * 这种时候改用**选择屏自己的时限**（抓包 `302` 的 `finTs` + 30 s 余量）兜底：
 * 选卡那一屏还在就照常显示（没有内存 / 没提权也能用），屏过了就一律收起。
 */
const bountyWin = computed(() => {
  const sel = netBounty.value?.round ?? 0;
  const last = bountyLastRound(sel);
  return last === null ? null : { sel, last };
});

/** 选择屏还没过（`finTs` 是服务端给的选择截止；+30 s 给时钟抖动）。 */
const bountySelectionLive = computed(() => {
  const fin = netBounty.value?.finTs ?? 0;
  return fin > 0 && nowMs.value / 1000 <= fin + 30;
});

/**
 * **这一拍还在悬赏选择阶段里吗**（用户 2026-12-05，ADR-0087）。
 *
 * 选卡那一屏是 `2 特训备战`（`103 特训备战重开` 是它重开的那一次）；进了 `3 备战`
 * 就是选完了 —— 回合号没变、候选却已经不能选，6 张卡必须立刻收起来。
 * `true` / `false` 是明确的答案，`null` = 读不到阶段（或内存还停在上一回合，
 * 抓包的 302 先到、poll 还没跟上）：调用方退回「按回合号」的判断，别拿旧阶段关新一档。
 */
const bountySelectPhase = computed<boolean | null>(() => {
  const st = live.value?.status;
  if (!st) return null;
  const sel = netBounty.value?.round ?? 0;
  // 302 说的选择回合和内存这一拍不是同一回合：相位说的是上一档，不能拿来判这一档
  if (sel > 0 && st.round !== sel) return null;
  return st.state === 2 || st.state === 103;
});

/**
 * **选项**还画不画：
 * ① 回合号还在选择回合内（`bountyWin.sel`；读不到当前回合时按选择屏时限兜底）；
 * ② 且阶段还停在选卡那两档（`bountySelectPhase` 为 `false` = 已经进备战 / 作战 → 收起）。
 */
const bountyOfferOpen = computed(() => {
  const w = bountyWin.value;
  if (!w) return true;
  const now = bountyRoundNow.value;
  const roundOpen = now > 0 ? now <= w.sel : bountySelectionLive.value;
  return roundOpen && bountySelectPhase.value !== false;
});

/** 悬赏怪出完的回合也过了（同上）：这一档**收尾**，选卡 / 额外怪一起收。 */
const bountyStateOpen = computed(() => {
  const w = bountyWin.value;
  if (!w) return true;
  const now = bountyRoundNow.value;
  return now > 0 ? now <= w.last : bountySelectionLive.value;
});

/**
 * **这一拍是不是还在悬赏选卡屏里**（用户 2026-12-12）：
 * 悬赏选择回合（R3 / R9 / R11）的 `2 特训备战` / `103 特训备战重开`。
 *
 * 为什么不复用 `bountySelectPhase`：那条是「6 张候选画不画」，`302` 的回合和内存这一拍
 * 对不上时它会返回 `null`（ADR-0087），而这里要的是「当前回合是不是选卡屏」——
 * 只认内存自己的 `round + state`，不依赖抓包到没到。
 *
 * 选卡屏里**不画当回合出怪**：这一回合的怪要等所有人选完才定（悬赏会额外加怪），
 * 提前画出来的只是排期表，和真正要打的这一场不是一回事。选完（`3 备战`）立刻恢复。
 */
const bountyPicking = computed(() => {
  const st = live.value?.status;
  if (!st) return false;
  return bountyLastRound(st.round) !== null && (st.state === 2 || st.state === 103);
});

/**
 * **抓包说「这一档有选项」，但 6 项都不是悬赏**（用户 2026-11-28：
 * 「R11 可能不出怪，而是给一些装备或策略奖励，这时 price 为 0 是正常的」）。
 *
 * R11 是三选一式混合档：可能是悬赏怪、可能是装备补给 / 机密商店、也可能是战术决策。
 * 这一档的 `302.specialPreparation` 照样发 6 项（`allybuff_select_*` / `hardbuff_select_*`），
 * 只是查不到 `autochess_bounties.json` —— 这不是「抓包失败」，更不是异常，界面上要如实说。
 */
const bountyOther = computed(() => {
  const nb = netBounty.value;
  // 选择回合已经过了：这一档的「不是悬赏」提示也一起收（否则 R3 的装备档会一路挂到 R8）
  if (!bountyOfferOpen.value) return null;
  if (!nb || !nb.slots.length || bountyOffer.value.length) return null;
  // 档名优先查 `effectChoiceInfoDict`（`hardbuff_select_1` = 战术决策、`equip_free_2` = 道具补给、
  // `artifact_paid_3` = 机密商店，ADR-0068）；查不到才退回老说法「装备 / 策略奖励」。
  const named = nb.spId ? (choiceInfoByKey.value.get(nb.spId)?.name ?? null) : null;
  const kind =
    named ??
    (nb.spId.startsWith("allybuff") || nb.spId.startsWith("hardbuff")
      ? "装备 / 策略奖励"
      : "非悬赏选项");
  return { round: nb.round, count: nb.slots.length, kind, spId: nb.spId };
});

/**
 * **非悬赏档的 6 张选项**（ADR-0068）：R11 的装备 / 策略奖励那一档，以前只写一句
 * 「本档是装备 / 策略奖励（6 项），不是悬赏」，等于把 6 个代号扔掉 ——
 * 现在按 `unitId` 查表铺成和悬赏候选同一套网格：装备画客户端图标 + 名字 + 阶数，
 * 策略奖励写卡名（悬停给卡面正文），查不到的才退回代号。
 */
const bountyOtherSlots = computed(() => {
  const nb = netBounty.value;
  if (!nb || !nb.slots.length || bountyOffer.value.length || !bountyOfferOpen.value) return [];
  return nb.slots.map((s) => {
    const shown = describePick(s.unitId);
    const reward = shown.reward;
    const meta = reward
      ? [reward.kindLabel, reward.tier > 0 ? `${reward.tier} 阶` : ""].filter(Boolean).join(" · ")
      : "";
    return {
      key: s.unitId,
      slot: s.slotId,
      label: shown.label,
      icon: reward?.icon ?? null,
      // 卡面第二行（和敌人卡的「其他 · 战力 N」同一格）：装备 / 策略奖励写类型 + 阶数
      meta,
      // 没有图标的（策略奖励 / 档位）在头像位画一个字：`策` = 策略奖励、`择` = 只对到档位
      glyph: reward ? (reward.kind === "buff" ? "策" : reward.kind === "choice" ? "择" : "装") : "",
      tip:
        (reward ? `${reward.name}${meta ? ` · ${meta}` : ""}` : "未识别的选项") +
        (reward?.desc ? `\n${reward.desc}` : ""),
    };
  });
});

/**
 * **本回合因悬赏额外加来的怪**（内存 `preparationStatus.effectEnemies`，ADR-0057）。
 *
 * 这是原来缺的那一半：`bountyOffer` 只是「机变那一屏有哪 6 张可选」，跟「这一回合真的会来哪只」
 * 没关系 —— 悬赏组件因此从来没在回合里出现过（用户 2026-11-25：「悬赏组件没有在当回合出现」）。
 */
const bountyNow = computed(() =>
  // 选卡屏里还没有「这一回合的额外怪」—— 所有人都选完才定，先不画（用户 2026-12-12）
  bountyPicking.value
    ? []
    : (liveBounty.value?.extra ?? []).map((e) => ({
        enemyId: e.enemyId,
        name: nameOf(e.enemyId),
        count: e.count,
        // 四维按**内存说的那一回合**算（不是记录板选中的回合）
        stats: bountyStatsOf(e.enemyId, scaleAtRound(bountyRoundNow.value), bountyRoundNow.value),
        override: overrideAt(e.enemyId, bountyRoundNow.value),
        title: `${nameOf(e.enemyId)} ×${e.count} · 本回合因悬赏额外加的怪`,
      })),
);

/** 选卡是「各选各的」还是「合作选一张」：抓包这一路没带这个标志，只有内存那份有 */
const bountyCoop = computed(() => (netBounty.value ? null : (liveBounty.value?.sp?.coop ?? null)));

/**
 * **谁选了第几张** —— 两路来源，抓包优先（ADR-0061）。
 *
 * ① 抓包：`302.specialPreparation.playersQueue`（+ `332` 增量）给出 `uidIndex + choice`，
 *    再用 `choice` 去 `slots` 里取 `unitId`。这条路不需要 OCR，也不依赖内存提权；
 * ② 内存：`live.bounty.sp.picks`（ADR-0057），抓包那一路没有时退回它。
 *
 * `choice < 0` = 这一位还没轮到 / 还没选（队列里排在后面的人），照实写「待选」，不猜
 * （用户 2026-12-09：「#号：还没选」改成「#号: 待选」，ADR-0140）。
 */
/** 选卡那一行显示谁：**敌人名优先**（用户 2026-11-28：「要显示敌人名称，而不是悬赏类型」），
 *  纯增益卡没有敌人时才退回卡标题（`悬赏·特异III` 这种）。 */
function pickLabel(card: { title: string; enemyName?: string | null }): string {
  return card.enemyName || card.title;
}

const bountyPicks = computed(() => {
  const nb = netBounty.value;
  // 两路来源先归一成 `{ uid, choice, unitId }`：抓包用 `choice`（候选下标）去 `slots` 取 id，
  // 内存那一路直接给 id（ADR-0061 / ADR-0057）。
  const rows =
    nb && nb.slots.length
      ? nb.picks.map((p) => ({
          uid: p.uidIndex,
          choice: p.choice,
          unitId: p.choice >= 0 ? (nb.slots.find((s) => s.slotId === p.choice)?.unitId ?? null) : null,
        }))
      : (liveBounty.value?.sp?.picks ?? []).map((p) => ({
          uid: p.uid,
          choice: p.choice,
          unitId: p.unitId ?? null,
        }));
  return rows.map((r) => {
    const shown = r.unitId ? describePick(r.unitId) : null;
    const chosen = r.choice >= 0 && !!shown?.known;
    const reward = shown?.reward ?? null;
    // 悬赏卡说「加哪只怪」，装备 / 策略奖励说类型（+ 阶数 / 卡面正文）
    const detail = shown?.card
      ? `（${shown.card.title}）` +
        (shown.enemyId ? `（加怪：${nameOf(shown.enemyId)}）` : "（纯增益，不加怪）")
      : reward
        ? `（${reward.kindLabel}${reward.tier > 0 ? ` · ${reward.tier} 阶` : ""}）` +
          (reward.desc ? `\n${reward.desc}` : "")
        : "";
    return {
      uid: r.uid,
      chosen,
      enemyId: shown?.enemyId ?? null,
      title: chosen ? shown!.label : r.choice >= 0 ? (r.unitId ?? `第 ${r.choice + 1} 张`) : "待选",
      tip: chosen
        ? `玩家 ${r.uid} 第 ${r.choice + 1} 张 →「${shown!.label}」${detail}`
        : `玩家 ${r.uid}：${r.choice >= 0 ? `第 ${r.choice + 1} 张（未识别）` : "待选"}`,
    };
  });
});

/**
 * **自己选的那张悬赏卡**（用户 2026-11-29）：
 *
 * > 「自己选择的悬赏怪的卡片需要持续到悬赏怪出现的回合结束时。例如 R3 的悬赏，选择后，
 * >   其信息卡需要显示在 ui 上到 R4 结束。」
 *
 * 选择回合一过，`bountyOffer` 整组收起（那一屏已经选不了了），可悬赏怪在 R3 / R4 **两场**都会来，
 * 卡面（头像 + 名字 + 四维）得还有地方看。① 那条（内存 `effectEnemies`）靠不住 ——
 * 2026-11-29 那局 R4 读到的就是 `悬赏额外=-1`（整份没读到），所以这张卡走抓包的选卡队列 +
 * 载荷查表，不依赖内存。
 *
 * 只看**自己**那一票（`recSelf`）；队友的选择仍在上面那行「选卡」里。
 */
const bountyMine = computed(() => {
  const self = recSelf.value;
  if (!self) return [];
  const nb = netBounty.value;
  let unitId: string | null = null;
  if (nb && nb.slots.length) {
    const pick = nb.picks.find((p) => p.uidIndex === self);
    if (pick && pick.choice >= 0) {
      unitId = nb.slots.find((s) => s.slotId === pick.choice)?.unitId ?? null;
    }
  } else {
    const pick = (liveBounty.value?.sp?.picks ?? []).find((p) => p.uid === self);
    unitId = pick?.unitId ?? null;
  }
  const entry = unitId ? bountyEntriesOf(bounties.value, [unitId])[0] : undefined;
  if (!entry) return [];
  return [
    {
      entry,
      fly: flyOf(entry.enemyId),
      stats: bountyStatsOf(entry.enemyId, roundScale.value, run.value.round),
      override: overrideAt(entry.enemyId, run.value.round),
    },
  ];
});

/** 要画的那张：本回合额外怪那一组已经画了同一只，就不重复画。 */
const bountyMineShow = computed(() =>
  bountyMine.value.filter((m) => !bountyNow.value.some((n) => n.enemyId === m.entry.enemyId)),
);

/** 这一张是不是自己选的那张（候选格里给它描一圈暗金，选完还认得出是哪张）。 */
function isMineCard(key: string): boolean {
  return bountyMine.value.some((m) => m.entry.key === key);
}

/**
 * 悬赏块头那行小字：**只说内存里读到的那一句**（ADR-0057）。
 *
 * 三种「空」必须分得开：
 *   · `live.bounty` 都没有 → 「悬赏未读到」（准备阶段 / 没进对局）；
 *   · 读到了、`extraKnown` 且空 → 「本回合没有额外怪」（服务端那张表在、是空的）；
 *   · 读到了、`!extraKnown` → 「额外怪没读到」（备战对象不在 / 字段对不上）。
 * 非悬赏回合（不在 R3/4/9/11）只说「不在悬赏档」，不解释别的。
 *
 * 时效（用户 2026-11-29）排在最前面：这一档收尾了 / 选项收了，先如实说这个，
 * 不再拿上一档的候选张数冒充现在。
 */
const bountyHead = computed(() => {
  const b = liveBounty.value;
  const nb = netBounty.value;
  const w = bountyWin.value;
  const now = bountyRoundNow.value;
  // 当前回合优先用内存（`now`）；没有内存时退回抓包里那个选择回合
  const r = now > 0 ? now : (nb?.round ?? 0);
  const where = r > 0 ? `R${r}` : "未进对局";

  // 选卡屏：出怪还没定，块头只说「选卡中」，不再报额外怪只数（用户 2026-12-12）
  if (bountyPicking.value) {
    const winName = bountyOther.value?.kind ?? "悬赏档";
    return `${where} · ${winName}，选卡中`;
  }

  if (w) {
    // 非悬赏档（战术决策 / 道具补给 / 机密商店…）用**档名**说话（ADR-0068）：
    // 这时候写「悬赏档」会让人以为漏看了悬赏卡。
    const winName = bountyOther.value?.kind ?? "悬赏档";
    // ① 读不到当前回合（还没进局 / 已结算 / 内存没连上）：改用选择屏时限说话。
    if (now <= 0) {
      return bountySelectionLive.value
        ? `选卡中 · ${winName}`
        : `未进对局 · ${winName}`;
    }
    // ② 手上这一档已经收尾（怪出完了）。当前回合若又是机变回合，说明新一档的 302 还没到。
    if (now > w.last) {
      if (isBountyRound(now)) return `${where} · 悬赏档，候选未到`;
      return `${where} · 悬赏档已过`;
    }
    // ③ 选择回合过了、怪还在出（R3 → R4）：选项收了，这一档还没结束。
    if (now > w.sel) {
      if (b && b.extraTotal > 0) return `${where} · 悬赏 +${b.extraTotal} 只`;
      return `${where} · 悬赏档进行中`;
    }
  }

  // 抓包这一路不需要内存提权：没内存但收到了 302，就把候选张数写在头上。
  // R11 那种给了装备 / 策略奖励的档，`slots` 有 6 项但一个悬赏都没有 —— 如实写「不是悬赏」。
  if (!b) {
    if (!nb) return `${where} · 悬赏未读到`;
    // 选卡阶段已经结束（阶段翻过 `2 特训备战`）：候选收起了，别再报「抓包候选 N 张」
    if (!bountyOfferOpen.value) return `${where} · 悬赏档`;
    const other = bountyOther.value;
    return other ? `${where} · 本档不是悬赏（${other.kind}）` : `${where} · 抓包候选 ${nb.slots.length} 张`;
  }
  if (b.extraTotal > 0) return `${where} · 悬赏 +${b.extraTotal} 只`;
  if (!bountyExtraOfRound(r)) return `${where} · 不在悬赏档`;
  return b.extraKnown ? `${where} · 悬赏档，本回合没有额外怪` : `${where} · 悬赏档，额外怪没读到`;
});


function bossName(bossId: string | null): string {
  if (!bossId) return "";
  return nameOf(acEnemies.value?.bossEnemyMap?.[bossId]?.enemyId) || bossId;
}

/** 敌人名（图鉴里的名字；个别带首尾引号，这里剥掉）。查不到就退回 id。 */
function nameOf(enemyId: string | null | undefined): string {
  if (!enemyId) return "";
  const raw = enemyFile.value?.enemies?.[enemyId]?.name;
  return raw ? raw.replace(/^"(.*)"$/, "$1") : enemyId;
}

/**
 * 首领的**本局生命**（活动表 `bossInfoDict[].bloodDataDict[mode]`）。
 *
 * 这是真数据，不是公式：本季每个 `boss_N` 按模式各给一个血量（标准 1 : 险境 3.33 : 绝境 8.33 :
 * 终极 13.89，`docs/adr/0041`）。图鉴里那条 600000 是「图鉴值」，实机终极是 3940000，差得很远，
 * 所以详情卡的生命优先取这个。非首领敌人（或数据里查不到）返回 `null`。
 */
function bossBloodOf(enemyId: string | null | undefined): number | null {
  if (!enemyId) return null;
  const map = acEnemies.value?.bossEnemyMap ?? {};
  for (const [bossId, ref] of Object.entries(map)) {
    if (ref?.enemyId !== enemyId) continue;
    return acEnemies.value?.bossInfoDict?.[bossId]?.bloodDataDict?.[modeId.value] ?? null;
  }
  return null;
}

/** 详情卡要展示的敌人（点小图标 / 点 Boss 进来） */
const detail = computed<EnemyDetail | null>(() => {
  const id = detailId.value;
  if (!id) return null;
  return enemyFile.value?.enemies?.[id] ?? null;
});

/**
 * **卫戍数据**：首领在卫戍协议里的「各难度模式表值」，只要生命（ADR-0121）。
 *
 * 来源是活动表 `bossInfoDict[].bloodDataDict`，按多人模式的四档难度列出来，
 * 并高亮本局所在的那一档。非首领 / 表里没有 → `null`，详情页就不画这一块。
 */
/** 多人模式的四档难度（与 `autochessScale` 同一套命名）：卫戍数据区按它列生命 */
const MULTI_MODE_TIERS: { tier: string; modeId: string }[] = [
  { tier: "标准", modeId: "mode_multi_funny" },
  { tier: "险境", modeId: "mode_multi_normal" },
  { tier: "绝境", modeId: "mode_multi_hard" },
  { tier: "终极", modeId: "mode_multi_abyss" },
];

function garrisonOf(enemyId: string | null | undefined): GarrisonInfo | null {
  if (!enemyId) return null;
  const file = acEnemies.value;
  for (const [bossId, ref] of Object.entries(file?.bossEnemyMap ?? {})) {
    if (ref?.enemyId !== enemyId) continue;
    const info = file?.bossInfoDict?.[bossId];
    return {
      bossId,
      isHiding: info?.isHidingBoss === true,
      modeId: modeId.value,
      tiers: MULTI_MODE_TIERS.map((t) => ({
        ...t,
        hp: info?.bloodDataDict?.[t.modeId] ?? null,
      })),
    };
  }
  return null;
}

/**
 * 第 14 / 15 回合那两只首领的**图鉴 id**（历史详情的「本局首领 / 隐藏首领」标签用）。
 *
 * 标签本身要能点进敌人详情（用户 2026-12-07：「历史记录第一个区块中的两个 boss tag 改成可点击的按钮」）。
 */
const histBossEnemyId = computed<string | null>(() => {
  const id = histMatch.value?.bossId;
  return id ? acEnemies.value?.bossEnemyMap?.[id]?.enemyId ?? null : null;
});
const histHiddenEnemyId = computed<string | null>(() => {
  const id = histMatch.value?.hiddenBossId;
  return id ? acEnemies.value?.bossEnemyMap?.[id]?.enemyId ?? null : null;
});

/**
 * 棋子图鉴：记一名干员的额外加成档位（ADR-0089）。一名干员一档，写 `config.chessBonus`；
 * 走补丁命令落盘并广播，别的窗口跟着更新（不用整份 `save_config`，免得把这一局记录抹掉）。
 */
function setChessBonus(charId: string, tier: number) {
  const next = { ...(config.chessBonus ?? {}), [charId]: tier };
  config.chessBonus = next;
  void api.saveChessBonus(next).catch(() => {
    /* 浏览器预览里也能写；真失败就算了，界面上这一档仍然生效 */
  });
}

/**
 * 设置页「按我的养成初始化」（ADR-0172）：读玩家 box 的精英化 / 等级，一次写满棋子图鉴的
 * 默认档位。没持有的干员写 0（无加成）；不在棋子图鉴里的手工键原样保留。
 */
const chessInitBusy = ref(false);
const chessInitMsg = ref("");
async function initChessBonusFromBox(): Promise<void> {
  if (chessInitBusy.value) return;
  chessInitBusy.value = true;
  chessInitMsg.value = "";
  try {
    const tiers = await api.playerChessTiers();
    const all = new Set<string>();
    for (const c of chessFile.value?.charChesses ?? []) if (c.charId) all.add(c.charId);
    if (!all.size) throw new Error("棋子数据还没读到");
    const bonus: Record<string, number> = {};
    for (const id of all) bonus[id] = typeof tiers[id] === "number" ? tiers[id] : 0;
    for (const [id, t] of Object.entries(config.chessBonus ?? {})) {
      if (!(id in bonus)) bonus[id] = t;
    }
    try {
      await api.saveChessBonus(bonus);
    } catch (e) {
      chessInitMsg.value = `写入失败：${errText(e)}`;
      return;
    }
    config.chessBonus = bonus;
    const owned = [...all].filter((id) => typeof tiers[id] === "number").length;
    chessInitMsg.value = `已写入 ${owned} 名 · 未持有 ${all.size - owned} 名按无加成`;
  } catch (e) {
    chessInitMsg.value = `读取失败：${errText(e)}`;
  } finally {
    chessInitBusy.value = false;
  }
}

const CELL_SIZE = CELL;
const boardW = computed(() => (roundLevel.value?.mapCols ?? 0) * CELL_SIZE);
const boardH = computed(() => (roundLevel.value?.mapRows ?? 0) * CELL_SIZE);

/** 棋盘上的「出」/「守」格（来自 tile，独立于路线，保证始终可见） */
function collectTileCells(level: MapLevel | null, key: string): RoutePoint[] {
  if (!level) return [];
  const pts: RoutePoint[] = [];
  for (let r = 0; r < level.mapRows; r++) {
    for (let c = 0; c < level.mapCols; c++) {
      if (level.tiles[level.map[r][c]]?.tileKey === key) pts.push({ row: r, col: c });
    }
  }
  return pts;
}
const startCells = computed(() => collectTileCells(roundLevel.value, "tile_start"));
const endCells = computed(() => collectTileCells(roundLevel.value, "tile_end"));

// ---- 敌人（特异 6 回合 + 本局抽中的 3 类 + 首领）----
const typeOptions = computed(() => enemyTypeOptions(acEnemies.value));
/** 固定的第 4 个计数器：特异（数据里 `count` 是 -1） */
const special = computed(() => specialOption(acEnemies.value));
/** 「游戏状态」里的计数器 = 特异 + 本局 3 类（顺序固定：特异在前） */
const counters = computed(() => counterTypes(run.value, typeOptions.value, special.value));

/**
 * 内存识别给出的「每回合属于哪一类」（认不出的回合不出现；见内核 `autoMarksOf`）。
 *
 * 2026-11-24（ADR-0046）：**手记那一套整块下线**（回合计数组件删了），所以「这一局记到哪」
 * 只剩这一个来源 —— 排期从内存读（ADR-0042），HUD 里不再有手点的地方。
 */
const autoMarks = computed(() => autoMarksOf(acEnemies.value, live.value));

/**
 * 当前回合号（用户 2026-11-24：「在第 N 回合，能知道当前已经出了几次各类敌人」）。
 * 实机回合优先（`liveRound`），没有实机状态时退回记录板上那个回合号。
 */
const countRound = computed(() => liveRound.value ?? run.value.round);
/**
 * **本回合的出怪类型**（`autoMarks[当前回合]`：特异 / 本局抽中的 3 类之一）。
 *
 * 用户 2026-12-02：「回合计数那里，把当回合的出怪类型加个高亮边框」—— 四个计数格的数字都是
 * **累计值**，光看数字分不出这一回合在打哪一类。
 *
 * 首领回合（14/15）**同样有类型**：那两回合的波次是 Boss + Boss 特色单位 + 特训敌人组成的，
 * 特训那一批照样带类型，所以照常描边（用户 2026-12-02：「首领回合有类型啊」）。
 * 只有「内存还没读到这一回合」或「整回合只认得出特异」时才是 null —— 那时一格都不描，
 * 不拿上一回合的类型凑。
 */
const nowType = computed<string | null>(() =>
  // 悬赏选卡屏里不高亮当回合类型（ADR-0222）：出怪还没定，选完（3 备战）才亮
  bountyPicking.value ? null : (autoMarks.value[countRound.value] ?? null),
);
/**
 * 某一类**到当前回合为止已经出了几个回合**（这就是「已出 N」的那个 N）。
 *
 * 2026-11-24 用户实测后改口径：原来数的是「整局排期里这一类一共几个回合」（不随回合走），
 * 第 3 回合就可能显示 `3/6`，看板上的数字和当前进度对不上。现在只数 `回合号 ≤ 当前回合` 的。
 */
const doneOf = (type: string) =>
  Object.entries(autoMarks.value).filter(([r, t]) => t === type && Number(r) <= countRound.value)
    .length;
/** 这一类还差几个回合没出现（满 = 0） */
const leftOf = (t: EnemyTypeOption) => Math.max(0, t.slots - doneOf(t.type));

/** 本局数据里**所有**类型（特异 + 8 类）：敌人图鉴全列，不看「本局抽中的 3 类」 */
const allOptions = computed<EnemyTypeOption[]>(() => {
  const m = new Map<string, EnemyTypeOption>();
  for (const o of [...(special.value ? [special.value] : []), ...typeOptions.value]) m.set(o.type, o);
  return [...m.values()];
});


/**
 * 「敌人图鉴」列的类型 = **数据里全部的类型**（特异 + 8 类），不是本局抽中的 3 类 ——
 * 用户 2026-11-24：「显示 7 类特训敌人和首领，形式就按当前来」。
 * 现在这一季的数据是 9 类（特异 + 8 个随机类型），全列；以后赛季变了跟着数据走，不写死数量。
 */
const dexTypes = computed<EnemyTypeOption[]>(() => allOptions.value);



/**
 * 图鉴里的首领 = **数据里全部的首领**（这一季 16 只：10 最终领袖 + 6 隐秘核心），不是只有本局那一只
 * —— 用户 2026-11-24：「图鉴首领类是空的，补全」。
 *
 * 分两组（与助手「敌人」页的「最终领袖 / 隐秘核心 · 最终领袖」同一口径），组内按 `sortId`。
 * 本局抽到的那两只（`HudRun.bossId` / `SceneGameData.hiddenBossId`）在格子上挂一枚「本局」。
 * 悬停里写全名 + 「首领 / 隐秘核心」+（本局）—— 平铺格子上不写名字，与特训那一类同一套口径。
 */
interface BossTile {
  bossId: string;
  enemyId: string;
  name: string;
  hidden: boolean;
  index: string;
  mine: boolean;
  title: string;
}

const bossDexGroups = computed<{ key: string; title: string; list: BossTile[] }[]>(() => {
  const file = acEnemies.value;
  const map = file?.bossEnemyMap ?? {};
  const mine = new Set(
    [run.value.bossId, hiddenBossRevealed.value ? hiddenBossId.value : null].filter((x): x is string => !!x),
  );
  const tiles: BossTile[] = [];
  for (const b of Object.values(file?.bossInfoDict ?? {})) {
    const enemyId = map[b.bossId]?.enemyId;
    if (!enemyId) continue;
    const name = nameOf(enemyId);
    const index = indexOf(enemyId);
    const hidden = !!b.isHidingBoss;
    const isMine = mine.has(b.bossId);
    tiles.push({
      bossId: b.bossId,
      enemyId,
      name,
      hidden,
      index,
      mine: isMine,
      title:
        `${name}（${hidden ? HIDDEN_BOSS_LABEL : "首领"}）${isMine ? " · 本局" : ""}` +
        (index ? ` · ${index}` : ""),
    });
  }
  // 组内按数据自己的顺序（`sortId`），组间：最终领袖在前、隐秘核心在后
  return [
    { key: "boss", title: "最终领袖", list: tiles.filter((x) => !x.hidden) },
    { key: "hidden", title: `${HIDDEN_BOSS_LABEL} · 最终领袖`, list: tiles.filter((x) => x.hidden) },
  ].filter((g) => g.list.length > 0);
});

// ---- 出怪识别读出来的那几样东西（ADR-0042）----

/** 记录板头部那枚**扫描状态标**（不是按钮，ADR-0060；文案 / 颜色 / 悬停解释在内核 `liveStatusOf`） */
const liveStatus = computed(() => liveStatusOf(live.value, live.value?.elevated ?? false));

/** 本回合实际出到的敌人（按 key 合并；多的一路在前） */
const liveComposition = computed(() => compositionOf(live.value, run.value.round));

// ---- 「游戏状态」组件（ADR-0044）：标题行 + 计数行 + 本回合出怪卡片 ----

/** 标题栏四段：难度 / 回合 / 阶段 / 倒计时（口径在 `hudStatus.statusHeadOf`） */
const statusHead = computed(() => statusHeadOf(live.value, modeLabel.value, nowMs.value));

/** 当前回合属于哪一类（只认内存排期；手记已下线，ADR-0046）—— 卡片的「特训 / 精英 / 普通」按这一类的面板取 */
const statusRoundType = computed(() => autoMarks.value[run.value.round] ?? null);

/** 这一类的「特训敌人」面板：敌人 id → 形态（同一只在多条随机组里出现时取最强的那个身份） */
const roundRoster = computed(() => {
  const t = statusRoundType.value;
  return t ? rosterOf(acEnemies.value, t, indexOf) : null;
});

const statusKinds = computed(() => cardKindsOf(roundRoster.value?.rows ?? null));

/**
 * 本回合敌人的**槽位形态**（特训 / 精英 / 普通）—— 详情卡算路线要用它，和是否展开某一类无关。
 * 2026-11-24 起「游戏状态」的卡片也能点开详情，所以不能只认「展开着的那一类」。
 */
const roundKinds = computed<Map<string, SlotKind>>(() => {
  const rank: Record<SlotKind, number> = { 特训: 3, 精英: 2, 普通: 1 };
  const out = new Map<string, SlotKind>();
  for (const row of roundRoster.value?.rows ?? []) {
    for (const c of row.cells) {
      const cur = out.get(c.id);
      if (!cur || rank[c.kind] > rank[cur]) out.set(c.id, c.kind);
    }
  }
  return out;
});

/** 首领敌人 id（卡片画大格 + 生命取本局生命） */
const bossEnemyIds = computed(() => {
  const out = new Set<string>();
  for (const ref of Object.values(acEnemies.value?.bossEnemyMap ?? {})) {
    if (ref?.enemyId) out.add(ref.enemyId);
  }
  return out;
});

/** 本回合的敌人卡片（内存实测；没有实测 = 空，组件给空态而不是拿预测冒充） */
/** `StatusCardKind` → 槽位形态（形状决定它替换哪一类模板槽位；首领 / 未知不走公式） */
const SLOT_OF_CARD: Record<string, SlotKind | null> = {
  special: "特训",
  elite: "精英",
  normal: "普通",
  boss: null,
  other: null,
};

const statusCards = computed(() =>
  roundCardsOf(
    liveComposition.value,
    statusKinds.value,
    (id) => bossEnemyIds.value.has(id),
    // 只数用战力公式算（与地图页同一内核）；算不出来时 `roundCardsOf` 自己退回内存实测
    (id, kind) => {
      const slot = SLOT_OF_CARD[kind] ?? null;
      return slot ? predictedOf(id, slot) : null;
    },
  ),
);

/** 本回合一共来几只（卡头的「3 种 · 11 只」里的后一半） */
const statusCardTotal = computed(() => statusCards.value.reduce((n, c) => n + c.count, 0));

// ---- 首领回合的干员输出（ADR-0116）：与游戏领袖战右侧「伤害排行」同源 ----

/**
 * 输出投影器（ADR-0210）：`outputGuard` 基线状态在这里，**每个窗口各一份**。
 * 两个窗口（实况窗 / 信息窗）各挂一份 `HudApp.vue`，所以这个实例必须在 `<script setup>` 顶层创建；
 * 写进 `hudOutput.ts` 的 module 级变量会让两个窗口共用同一份基线。
 */
const outputProjection = createOutputProjection();

/**
 * 记录侧投影：`recRecords` 在两处来源之间切换（本局记录 / 历史详情），所以整份传进去。
 * 只在这里调一次 `record()`，三个 computed 都从它派生。
 */
const recordProjection = computed(() =>
  outputProjection.record({
    records: recRecords.value,
    self: recSelf.value,
    recordOutputTotal: config.recordOutputTotal === true,
    resolver: chessResolver.value,
  }),
);
const bossRoundViews = computed(() => recordProjection.value.bossRoundViews);
const bossOutputByRound = computed(() => recordProjection.value.byRound);
const recOutputBoss = computed(() => recordProjection.value.bossMode);

/** 实况侧投影：每拍只调一次 `live()`，guard 只在这次求值里推进（诊断也只生成一次） */
const liveProjection = computed(() =>
  outputProjection.live({
    status: live.value?.status ?? null,
    records: recRecords.value,
    self: recSelf.value,
    resolver: chessResolver.value,
  }),
);
const bossDmgRows = computed(() => liveProjection.value.bossDmgRows);
const bossRound = computed(() => liveProjection.value.bossRound);
const liveOutputRows = computed(() => liveProjection.value.liveOutputRows);
const liveOutputTotal = computed(() => liveProjection.value.liveOutputTotal);
const liveOutputTotalDps = computed(() => liveProjection.value.liveOutputTotalDps);
const liveOutputRound = computed(() => liveProjection.value.liveOutputRound);
const liveBattleSecs = computed(() => liveProjection.value.liveBattleSecs);

/** 实况输出卡的图表悬停（ADR-0221）：口径标签按当时的首领回合决定。 */
function showLiveDmgTip(ev: PointerEvent | FocusEvent, row: DmgTipData) {
  showDmgTip(
    ev,
    row,
    liveOutputRound.value,
    bossRound.value,
    bossRound.value ? "占我方对领袖" : "占本场",
  );
}
// 回合 / 首领口径切换时，输出卡会换内容，悬停卡跟着收起
watch([liveOutputRound, bossRound], hideDmgTip);

/** 首领回合的数值视图：总伤害 / DPS（ADR-0161） */
const bossMetric = ref<"damage" | "dps">("damage");
/** 实况输出卡的数值视图：总伤害 / DPS（ADR-0161） */
const liveMetric = ref<"damage" | "dps">("damage");

/** 实况窗最多画 8 行（榜单本身只有 3 条，留余量给以后扩榜） */
const bossDmgList = computed(() => bossDmgRows.value.slice(0, 8));
const bossDmgHp = computed(() => live.value?.status?.bossHp ?? 0);
const bossDmgRound = computed(() => live.value?.status?.round ?? 0);

/** 输出卡下半截的标题：首领回合是「对领袖」，其余是「合计」。 */
const liveOutputLabel = computed(() => {
  if (bossRound.value) return liveMetric.value === "dps" ? "对领袖 DPS" : "对领袖合计";
  return liveMetric.value === "dps" ? "总 DPS" : "合计";
});

/**
 * OBS 直播源输出卡（ADR-0230）：不显示「总伤害 / DPS」切换，首领回合把两者并排写在一格 ——
 * `总伤|DPS/s`，没读到时长那一侧写 `—`；普通回合只写总伤。桌面仍按 `liveMetric` 两档切换。
 */
function obsOutputDual(damage: number, dps: number): string {
  return `${compactStat(damage)}|${dps > 0 ? `${compactStat(dps)}/s` : "—"}`;
}

/** 输出卡数值格的文案：OBS 只在首领回合画这张卡（ADR-0231），同格双值；桌面按 `liveMetric`（ADR-0161 / 0179）。 */
function liveOutputDmgText(r: { damage: number; dps: number }): string {
  if (!IS_OBS) {
    return liveMetric.value === "dps"
      ? r.dps > 0
        ? compactStat(r.dps)
        : "—"
      : compactStat(r.damage);
  }
  return obsOutputDual(r.damage, r.dps);
}

/**
 * 是不是**联防阶段**（`state 5 = HELP_BATTLE`，ADR-0129）。
 *
 * 这一阶段队友的干员会整队站到你的场上，客户端报的行既不是你的、也没法稳定分出「谁是谁」，
 * 所以整块输出卡干脆不画 —— 宁可空着，也不给一个会误导人的榜。
 */
const inHelpBattle = computed(() => live.value?.status?.state === 5);
// 联防阶段整块输出卡不画，悬停卡也不能留在屏幕上
watch(inHelpBattle, hideDmgTip);

/**
 * 我方那截的口径说明（ADR-0203）：这张表和上面「对领袖」**不是同一本账**。
 *
 * 2026-12-13 那局实测：游戏榜单上艾丽妮一个人对领袖就有 622.8w，而这张表连她带队友
 * 五个人打所有敌人才 619.3w —— 榜单那份里还有这张表没有的伤害（伊比利亚盟约的跳伤 /
 * 弹射等）。所以鼠标停在标题上时把口径说清楚，别让人横着比。
 */
const outputScopeTip = computed(() =>
  bossRound.value
    ? "首领回合：这一截用客户端上行里「每一下领袖伤害」的累加（不截断、含无主伤害），" +
      "比客户端统计表准得多；每行悬停里同时给出表那份做参考。"
    : "客户端统计（BattleStats.charAdvancedStats）：打所有敌人，召唤物/装置已并回召唤者。" +
      "与上面「对领袖 · 榜单前三」不是同一本账 —— 榜单只算对领袖，而且含这张表里没有的伤害来源" +
      "（如盟约的跳伤 / 弹射），两边不要直接横比。",
);
/** 每位玩家的总伤害比例（游戏另一格 `bossDamageRatio`）—— 口径还在核对，先不上屏 */

/**
 * 实况窗各块的折叠状态（用户 2026-12-06：「所有卡片添加一个折叠按钮」）。
 *
 * **这次运行里**点过的记在 `liveShut`；没点过的按设置页里那档「默认折叠」走（ADR-0143）。
 * 也就是说：设置改的是**下次打开时**的初值，本次已经手动展开 / 收起的仍以手动为准。
 * 键：`boss` / `bonds` / `rounds` / `mobs` / `output` / `bounty`（= `LiveCardId`；`bossdmg` 已并进 `output`，ADR-0176）。
 */
const liveShut = ref<Record<string, boolean>>({});
/** 设置页里那一档「默认折叠」（`config.liveCards[id].folded === true`） */
function liveCardFoldedDefault(id: LiveCardId): boolean {
  return config.liveCards?.[id]?.folded === true;
}
/** 这一块现在折着吗：本次点过就用这次的，没点过就看设置的默认值 */
function shut(key: LiveCardId): boolean {
  const picked = liveShut.value[key];
  return picked === undefined ? liveCardFoldedDefault(key) : picked === true;
}
function toggleLiveBlock(key: LiveCardId) {
  liveShut.value = { ...liveShut.value, [key]: !shut(key) };
}

/**
 * OBS 直播源的自动折叠（ADR-0231）：首领回合自动把盟约 / 出现回合 / 本回合出怪收起，
 * 给输出卡腾位置；离开首领回合再展开。只写本次视图状态 `liveShut`、不落盘；
 * 中控台仍可在这一回合里 set 打开，下一个首领回合再自动收起。
 */
const OBS_BOSS_AUTOFOLD: readonly LiveCardId[] = ["bonds", "rounds", "mobs"];
if (IS_OBS) {
  watch(
    () => (bossRound.value ? liveOutputRound.value || 1 : 0),
    (bossRoundNo) => {
      const next = { ...liveShut.value };
      for (const k of OBS_BOSS_AUTOFOLD) next[k] = bossRoundNo > 0;
      liveShut.value = next;
    },
    { immediate: true },
  );
}

/**
 * **实况窗的卡片偏好**（ADR-0143，设置页第一组）：宽度 + 每张卡片「显示 / 默认折叠」。
 *
 * 两份都落 `config`（`liveWidth` / `liveCards`），写入口只有一个补丁命令
 * `save_live_layout` —— Rust 落盘后广播 `live-layout` 并**重摆实况窗**（宽度是窗口尺寸）。
 * 两个窗口各自有一份 `config` 副本，所以这里写完也把本窗口那份先改掉，界面不用等广播。
 */
function liveCardOn(id: LiveCardId): boolean {
  return config.liveCards?.[id]?.on !== false;
}
const liveCardsOnCount = computed(() => LIVE_CARDS.filter((c) => liveCardOn(c.id)).length);
/** 设置页滑杆 / 显示值：没配过 = 320（与 Rust 的缺省同一口径） */
const liveWidthSetting = computed(() => {
  const w = config.liveWidth;
  return typeof w === "number" && Number.isFinite(w) ? w : LIVE_WIDTH_DEFAULT;
});

/**
 * 写实况窗卡片布局。宽度滑杆拖动时也会连续发：与外观同样合并——
 * 同时最多一个 save_live_layout 在飞，期间只保留最新一份 pending。
 */
let liveLayoutPending: {
  width: number | null;
  cards: Record<string, { on?: boolean; folded?: boolean }> | null;
} | null = null;
let liveLayoutSaving = false;
let liveLayoutIdle: Promise<void> = Promise.resolve();
function patchLiveLayout(patch: {
  width?: number;
  cards?: Record<string, { on?: boolean; folded?: boolean }>;
}): Promise<void> {
  const width = patch.width ?? config.liveWidth ?? null;
  const cards = patch.cards ?? config.liveCards ?? null;
  config.liveWidth = width;
  config.liveCards = cards;
  liveLayoutPending = { width, cards };
  if (!liveLayoutSaving) {
    liveLayoutSaving = true;
    liveLayoutIdle = (async () => {
      try {
        while (liveLayoutPending) {
          const sending = liveLayoutPending;
          liveLayoutPending = null;
          try {
            await api.saveLiveLayout(sending);
          } catch (e) {
            api.logMark(`[live-layout] 存盘失败：${errText(e)}`);
          }
          if (liveLayoutPending) {
            await new Promise<void>((resolve) => window.setTimeout(resolve, 16));
          }
        }
      } finally {
        liveLayoutSaving = false;
      }
    })();
  }
  return liveLayoutIdle;
}

/** 宽度滑杆：拖动过程中就写 — 输入事件走合并队列，最多一帧一个重摆。 */
function setLiveWidth(e: Event): void {
  const v = Number((e.target as HTMLInputElement).value);
  if (!Number.isFinite(v)) return;
  const width = Math.round(v);
  if ((config.liveWidth ?? LIVE_WIDTH_DEFAULT) === width) return;
  void patchLiveLayout({ width });
}

/** 「显示」开关：**至少留一张**（全关掉实况窗会剩一块空底，挡住游戏画面上的点击） */
function toggleLiveCard(id: LiveCardId): void {
  const on = liveCardOn(id);
  if (on && liveCardsOnCount.value <= 1) return;
  const cards = { ...(config.liveCards ?? {}) };
  cards[id] = { ...(cards[id] ?? {}), on: !on };
  void patchLiveLayout({ cards });
}

/** 「默认折叠」开关：改的是初值，本次已经手动折 / 展过的那块不跟着动（见 `shut`） */
function toggleLiveCardFolded(id: LiveCardId): void {
  const folded = liveCardFoldedDefault(id);
  const cards = { ...(config.liveCards ?? {}) };
  cards[id] = { ...(cards[id] ?? {}), folded: !folded };
  void patchLiveLayout({ cards });
}

/**
 * **实况窗外观**（ADR-0236）：四级字体的字号 / 文字透明度 + 卡片底色 / 不透明度 /
 * 显示方式 / 密度。归一化后的默认值就是当前观感；写入口是补丁命令
 * `save_live_appearance`（落盘 + 广播 `live-appearance`）。
 *
 * 只有桌面实况窗（`hud`，非 OBS）拿到这些 CSS 变量与 data 属性 —— OBS 有自己单独的
 * 340×1200 直播版式（ADR-0227 / 0229 / 0231），不跟这份设置走。
 */
const liveLook = computed(() => normalizeLiveAppearance(config.liveAppearance));
const liveLookUsesCardFill = computed(() => liveLook.value.cardStyle === "filled");
const liveLookActive = IS_LIVE && !IS_OBS;
const liveLookStyle = computed(() =>
  liveLookActive ? liveAppearanceCssVars(liveLook.value) : undefined,
);
const liveLookAttrs = computed(() =>
  liveLookActive
    ? { "data-lv-style": liveLook.value.cardStyle }
    : {},
);
/** 设置页四行的展示值：把归一化后的倍率 / 透明度 / 颜色 / 取色器初值一起算好 */
const liveFontRows = computed(() =>
  LIVE_FONT_TIERS.map((t) => {
    const color = liveLook.value.textColor[t.id] ?? null;
    const pickColor = color ?? LIVE_FONT_COLOR_FALLBACK[t.id];
    return {
      ...t,
      scale: Math.round(liveLook.value.fontScale[t.id] * 100),
      opacity: Math.round(liveLook.value.textOpacity[t.id] * 100),
      color,
      colorPick: pickColor,
      colorTitle: color ? `文字颜色 ${color.toUpperCase()}` : "原配色（点击改色）",
      colorStyle: { background: pickColor },
    };
  }),
);

/**
 * 写一份完整外观：先改本窗口这份 config，再落盘 + 广播给另一个窗口。
 *
 * 拖动时 input 很密：同一时刻只放一个写请求在飞，期间来的更新只覆盖 pending
 * （只保留最新一份）；这次飞完若还有 pending，隔约一帧把最新那份发出去。
 * 不是每个 input 都写盘，但实况窗收到的是连续的最新值、最终落盘的是最后状态。
 */
let liveAppearancePending: LiveAppearance | null = null;
let liveAppearanceSaving = false;
let liveAppearanceIdle: Promise<void> = Promise.resolve();
function patchLiveAppearance(next: LiveAppearance): Promise<void> {
  const normalized = normalizeLiveAppearance(next);
  config.liveAppearance = normalized;
  liveAppearancePending = normalized;
  if (!liveAppearanceSaving) {
    liveAppearanceSaving = true;
    liveAppearanceIdle = (async () => {
      try {
        while (liveAppearancePending) {
          const sending = liveAppearancePending;
          liveAppearancePending = null;
          try {
            await api.saveLiveAppearance(sending);
          } catch (e) {
            api.logMark(`[live-appearance] 存盘失败：${errText(e)}`);
          }
          if (liveAppearancePending) {
            await new Promise<void>((resolve) => window.setTimeout(resolve, 16));
          }
        }
      } finally {
        liveAppearanceSaving = false;
      }
    })();
  }
  return liveAppearanceIdle;
}

/** 四级字号：滑杆值是整数百分比（80–200），存成倍率（0.8–2）。 */
function setLiveFontScale(tier: LiveFontTier, e: Event): void {
  const v = Number((e.target as HTMLInputElement).value) / 100;
  if (!Number.isFinite(v)) return;
  const cur = liveLook.value;
  if (cur.fontScale[tier] === v) return;
  void patchLiveAppearance({ ...cur, fontScale: { ...cur.fontScale, [tier]: v } });
}

/** 四级文字透明度：滑杆值是整数百分比（0–100），存成 0–1。 */
function setLiveTextOpacity(tier: LiveFontTier, e: Event): void {
  const v = Number((e.target as HTMLInputElement).value) / 100;
  if (!Number.isFinite(v)) return;
  const cur = liveLook.value;
  if (cur.textOpacity[tier] === v) return;
  void patchLiveAppearance({ ...cur, textOpacity: { ...cur.textOpacity, [tier]: v } });
}

/** 四级文字颜色：事件取色盒的 `#rrggbb`；传 null = 还原这一级的原配色。 */
function setLiveTextColor(tier: LiveFontTier, e: Event | null): void {
  const cur = liveLook.value;
  const value = e ? (e.target as HTMLInputElement).value : null;
  if (cur.textColor[tier] === value) return;
  void patchLiveAppearance({ ...cur, textColor: { ...cur.textColor, [tier]: value } });
}

function setLiveCardColor(e: Event): void {
  const cur = liveLook.value;
  const value = (e.target as HTMLInputElement).value;
  if (cur.cardColor === value) return;
  void patchLiveAppearance({ ...cur, cardColor: value });
}

function setLiveCardOpacity(e: Event): void {
  const v = Number((e.target as HTMLInputElement).value) / 100;
  if (!Number.isFinite(v)) return;
  const cur = liveLook.value;
  if (cur.cardOpacity === v) return;
  void patchLiveAppearance({ ...cur, cardOpacity: v });
}

/** 盟约间隔：滑杆整数 px（0–20），行距与列距共用；输入事件即生效。 */
function setLiveBondGap(e: Event): void {
  const v = Number((e.target as HTMLInputElement).value);
  if (!Number.isFinite(v)) return;
  const cur = liveLook.value;
  if (cur.bondGap === v) return;
  void patchLiveAppearance({ ...cur, bondGap: v });
}

function setLiveCardStyle(style: LiveCardStyle): void {
  if (liveLook.value.cardStyle === style) return;
  void patchLiveAppearance({ ...liveLook.value, cardStyle: style });
}

function resetLiveAppearance(): void {
  void patchLiveAppearance(LIVE_APPEARANCE_DEFAULT);
}

/**
 * 记录页「我方输出」：默认**对领袖**（上行逐击，ADR-0204 §17）；
 * 勾上「含小怪」则切回客户端统计的总输出。
 */
function toggleRecordOutput(e: Event): void {
  config.recordOutputTotal = (e.target as HTMLInputElement).checked;
  void saveConfig();
}

// ---- 设置页第二组：全局热键（ADR-0144）----

/** 缺省热键：`Ctrl+Alt+H` 显示 / 隐藏、`Ctrl+Alt+S` 截图（与 Rust `default_hotkeys` 同源） */
const HOTKEY_DEFAULT: { toggle: HotkeySpec; shot: HotkeySpec } = {
  toggle: { text: "Ctrl+Alt+H", vk: 0x48, ctrl: true, alt: true, shift: false, win: false },
  shot: { text: "Ctrl+Alt+S", vk: 0x53, ctrl: true, alt: true, shift: false, win: false },
};
/** 配置里的两条热键（没配过就看缺省） */
const hotkeys = computed(() => ({
  toggle: config.hotkeys?.toggle ?? HOTKEY_DEFAULT.toggle,
  shot: config.hotkeys?.shot ?? HOTKEY_DEFAULT.shot,
}));

/** 正在录哪一条（`null` = 没在录）。录制时全局 `keydown` 被接管，Esc 取消 */
const hotkeyCapturing = ref<"toggle" | "shot" | null>(null);
/** 退出确认卡一开就停掉热键录制：Esc 归确认卡（ADR-0235） */
watch(exitConfirmOpen, (open) => {
  if (open) hotkeyCapturing.value = null;
});
/** 两条热键此刻登记上了没有（`false` = 被别的程序占着） */
const hotkeyStatus = ref<{ toggle: boolean; shot: boolean } | null>(null);

async function refreshHotkeyState(): Promise<void> {
  try {
    hotkeyStatus.value = await api.hotkeyState();
  } catch {
    hotkeyStatus.value = null;
  }
}

function startHotkeyCapture(which: "toggle" | "shot"): void {
  hotkeyCapturing.value = hotkeyCapturing.value === which ? null : which;
}

/**
 * 键盘事件 → Windows 虚拟键码。只收常见键：字母 / 数字 / `F1`–`F12` / 方向与编辑键 /
 * 几个符号键。收不到就返回 `null`（当作没按，别把不认识的键写进配置）。
 */
function vkOfKey(e: KeyboardEvent): number | null {
  const k = e.key;
  if (/^[a-z]$/i.test(k)) return k.toUpperCase().charCodeAt(0);
  if (/^[0-9]$/.test(k)) return k.charCodeAt(0);
  const f = /^F(?:([1-9])|1([0-2]))$/.exec(k);
  if (f) return 111 + Number(f[1] ?? `1${f[2]}`);
  const table: Record<string, number> = {
    " ": 0x20,
    Tab: 0x09,
    Enter: 0x0d,
    Backspace: 0x08,
    ArrowLeft: 0x25,
    ArrowUp: 0x26,
    ArrowRight: 0x27,
    ArrowDown: 0x28,
    Home: 0x24,
    End: 0x23,
    PageUp: 0x21,
    PageDown: 0x22,
    Insert: 0x2d,
    Delete: 0x2e,
    "-": 0xbd,
    "=": 0xbb,
    "[": 0xdb,
    "]": 0xdd,
    ";": 0xba,
    "'": 0xde,
    ",": 0xbc,
    ".": 0xbe,
    "/": 0xbf,
    "\\": 0xdc,
    "`": 0xc0,
  };
  return table[k] ?? null;
}

/** 显示名里那一段（`ArrowLeft` → `Left`、` ` → `Space`；字母数字就是它自己） */
function keyLabelOf(e: KeyboardEvent): string {
  const k = e.key;
  if (k === " ") return "Space";
  if (/^[a-z]$/i.test(k)) return k.toUpperCase();
  if (/^[0-9]$/.test(k)) return k;
  if (/^F(?:[1-9]|1[0-2])$/.test(k)) return k.toUpperCase();
  const named: Record<string, string> = {
    ArrowLeft: "Left",
    ArrowUp: "Up",
    ArrowRight: "Right",
    ArrowDown: "Down",
    PageUp: "PgUp",
    PageDown: "PgDn",
    Backspace: "Backspace",
    Enter: "Enter",
    Tab: "Tab",
    Home: "Home",
    End: "End",
    Insert: "Ins",
    Delete: "Del",
  };
  if (named[k]) return named[k];
  return k.length === 1 ? k.toUpperCase() : k;
}

function sameHotkey(a: HotkeySpec, b: HotkeySpec): boolean {
  return (
    a.vk === b.vk && a.ctrl === b.ctrl && a.alt === b.alt && a.shift === b.shift && a.win === b.win
  );
}

/**
 * 录制那一拍：至少一个修饰键（否则全局热键会把普通按键从游戏手里抢走）；
 * 两条热键不许撞同一个组合（Rust 那边第二条也会登记失败）。
 */
function onHotkeyKeydown(e: KeyboardEvent): void {
  if (!hotkeyCapturing.value) return;
  e.preventDefault();
  e.stopPropagation();
  if (e.key === "Escape") {
    hotkeyCapturing.value = null;
    return;
  }
  const vk = vkOfKey(e);
  if (vk === null) return; // 纯修饰键 / 不认识的键
  const ctrl = e.ctrlKey;
  const alt = e.altKey;
  const shift = e.shiftKey;
  const win = e.metaKey;
  if (!ctrl && !alt && !shift && !win) return; // 至少要一个修饰键
  const spec: HotkeySpec = {
    text: [ctrl && "Ctrl", alt && "Alt", shift && "Shift", win && "Win", keyLabelOf(e)]
      .filter(Boolean)
      .join("+"),
    vk,
    ctrl,
    alt,
    shift,
    win,
  };
  const which = hotkeyCapturing.value;
  const other = which === "toggle" ? hotkeys.value.shot : hotkeys.value.toggle;
  if (sameHotkey(spec, other)) return; // 撞另一条：不接，继续录
  hotkeyCapturing.value = null;
  void saveHotkeys(which, spec);
}

/** 存一条热键：落盘 → Rust 重登记 → 广播 `hotkey-state`（这里先把本地那份改掉，界面不等广播） */
async function saveHotkeys(which: "toggle" | "shot", spec: HotkeySpec): Promise<void> {
  const next = { toggle: hotkeys.value.toggle, shot: hotkeys.value.shot, [which]: spec };
  config.hotkeys = next;
  try {
    await api.setHotkeys(next);
  } catch (e) {
    api.logMark(`[hotkey] 存盘失败：${errText(e)}`);
  }
}

// ---- 设置页脚：版本信息 ----

/** 应用版本（`self_check` 给的 `appVersion`） */
const appVersion = ref("");
/** 数据包版本行：`2.8.01 · 2026-12-08`（`manifest.json` 的客户版本 + 生成日期） */
const dataVersion = ref("");

async function loadVersions(): Promise<void> {
  try {
    appVersion.value = (await api.selfCheck()).appVersion;
  } catch {
    appVersion.value = "";
  }
  try {
    const res = await fetch("manifest.json", { cache: "no-store" });
    if (res.ok) {
      const m = (await res.json()) as { sourceClientVersion?: string; generatedAt?: string };
      const day = (m.generatedAt ?? "").slice(0, 10);
      dataVersion.value = [m.sourceClientVersion, day].filter(Boolean).join(" · ");
    }
  } catch {
    dataVersion.value = "";
  }
}

/** 上一条 `[bounty-ui]` 诊断行（内容没变就不重复写 app.log）。 */
let lastBountyUiLog = "";

/**
 * 【诊断】悬赏块这一拍到底画了什么，写一行进 `app.log`。
 *
 * 用户 2026-11-30：「在当前回合出怪下面，四张普通出怪卡片以悬赏的布局显示了」——
 * 悬赏块里有四段网格（本回合额外怪 / 已选 / 候选 / 特训），光看内存日志分不清
 * 是哪一段在画。这一行把四段的 id 一起写下来，下次实机直接对。
 *
 * 只在内容变化时写；两个窗口各挂一份（`label` 能区分是实况窗还是信息窗）。
 * ADR-0087 之后把 `state` / `selectPhase` 也写进来：候选该不该收，先看这两个值。
 */
watch(
  [
    bountyNow,
    bountyOffer,
    bountyMineShow,
    bountyPicks,
    bountyOfferOpen,
    bountySelectPhase,
    bountyPicking,
    statusCards,
  ],
  () => {
    const b = live.value?.bounty;
    const now = bountyNow.value.map((o) => `${o.enemyId}x${o.count}`).join(",");
    const offer = bountyOffer.value.map((o) => o.entry.key).join(",");
    const mine = bountyMineShow.value.map((o) => o.entry.key).join(",");
    const picks = bountyPicks.value.map((p) => `${p.uid}:${p.title}`).join(",");
    const st = statusCards.value.map((c) => `${c.id}x${c.count}`).join(",");
    void nextTick(() => {
      // DOM 里的真实张数：**哪一段在画**以它为准（避免「组件算的」和「屏幕上看到的」对不上）
      const cards = [...document.querySelectorAll(".hud-bounty .bounty-card")];
      const domNow = cards.filter((e) => e.classList.contains("now")).length;
      const domMine = cards.filter((e) => e.classList.contains("mine")).length;
      const domTitles = cards
        .slice(0, 8)
        .map((e) => (e.querySelector(".st-name")?.textContent ?? "").trim())
        .join("|");
      // 「选卡」那一行（最多 4 个玩家各一枚小格子）：用户说的「四张」也可能是它
      const domPicks = [...document.querySelectorAll(".hud-bounty .bounty-pick")]
        .map((e) => (e.textContent ?? "").trim())
        .join("|");
      // 状态块（当前回合出怪）也一起记：用户说「四张普通出怪卡」可能其实是这一段
      const stCards = [...document.querySelectorAll(".hud-status .st-card")];
      const stTitles = stCards
        .slice(0, 8)
        .map((e) => (e.querySelector(".st-name")?.textContent ?? "").trim())
        .join("|");
      const line =
        `[bounty-ui] label=${GROUP} R${bountyRoundNow.value} ` +
        `state=${live.value?.status?.state ?? "-"} selectPhase=${bountySelectPhase.value} ` +
        `picking=${bountyPicking.value} ` +
        `offerOpen=${bountyOfferOpen.value} stateOpen=${bountyStateOpen.value} ` +
        `src=${b?.src || "-"} extraKnown=${b?.extraKnown ?? "-"} players=${b?.players?.length ?? 0} ` +
        `now=[${now}] offer=[${offer}] mine=[${mine}] picks=[${picks}] statusCards=[${st}] ` +
        `domCards=${cards.length} domNow=${domNow} domMine=${domMine} domTitles=[${domTitles}] ` +
        `domPicks=${domPicks} domStCards=${stCards.length} domStTitles=[${stTitles}]`;
      // 内容没变就不写（`live` 每拍推送、computed 会重建引用，不然会刷屏）
      if (line === lastBountyUiLog) return;
      lastBountyUiLog = line;
      api.logMark(line);
    });
  },
);

/**
 * `[output-guard]` 诊断（ADR-0210）：投影器只返回日志行，这里逐条写 app.log。
 *
 * 与原来的触发点一致：这个 watch 注册时第一次求值 `liveProjection`（`immediate: true`），
 * 所以首拍的基线诊断也会写出去。投影器里 guard 的状态跨拍存活，只在这次求值里推进一次。
 */
watch(
  liveProjection,
  (p) => {
    for (const line of p.diagnostics) api.logMark(line);
  },
  { immediate: true },
);

/**
 * 【诊断】「输出」卡这一拍画了什么：内存给了几行、布阵认得出几只、过滤后剩几行、DOM 里真实几行。
 *
 * 用户 2026-12-07：「还是有的回合没有输出，特别是有悬赏的那几回合」—— Rust 侧 `[bossout]`
 * 每回合都有数，所以要么是前端这一层把行全滤掉了（布阵读错 / 读残），要么是卡片压根没渲染。
 * 只在内容变化时写一行（`live` 每拍推送）。
 */
let lastOutputUiLog = "";
watch([liveOutputRows, liveOutputRound, bossDmgRows, () => liveProjection.value.otherRows], () => {
  const raw = live.value?.status?.charOutput ?? [];
  const round = liveOutputRound.value;
  const field = liveProjection.value.field;
  const rawIds = [...new Set(raw.map((c) => c.charId))];
  const shown = liveOutputRows.value;
  const missIds = field ? rawIds.filter((id) => !field.has(id)) : [];
  const otherN = liveProjection.value.otherRows;
  // **画出来的行**（ADR-0204 §18）：只记 `raw` 的话，「屏上多一行」到底是哪一行永远查不出来 ——
  // 用户 2026-12-14 05:0x 的「残留数据行」就是靠这一格定位的（`shownIds` 里多出来的那个键）。
  const shownIds = shown.map((r) => r.charId);
  const boardIds = bossDmgRows.value.map((r) => `${r.uid}-${r.chess}`);
  void nextTick(() => {
    const sec = document.querySelector<HTMLElement>(".hud-output");
    const rect = sec?.getBoundingClientRect();
    const dom = sec?.querySelectorAll(".bd-row").length ?? 0;
    const line =
      `[output-ui] label=${GROUP} R${round} state=${live.value?.status?.state ?? "-"} ` +
      `view=${live.value?.status?.viewIndex ?? 0} self=${recSelf.value} ` +
      `raw=${rawIds.length} field=${field ? field.size : "null"} shown=${shown.length} ` +
      `other=${otherN} sec=${sec ? 1 : 0} dom=${dom} up=${bossRound.value ? 1 : 0} ` +
      `box=${rect ? `${Math.round(rect.top)}..${Math.round(rect.bottom)}/${Math.round(window.innerHeight)}` : "-"} ` +
      `rawIds=[${rawIds.slice(0, 12).join(",")}] miss=[${missIds.slice(0, 12).join(",")}] ` +
      `shownIds=[${shownIds.slice(0, 12).join(",")}] board=[${boardIds.join(",")}]`;
    if (line === lastOutputUiLog) return;
    lastOutputUiLog = line;
    api.logMark(line);
  });
});

/**
 * 某只敌人在某一回合的**预测四维**（加成后；与详情卡 / 悬赏卡 / `[enemy-stat]` 对表同一套口径）。
 *
 * 首领的生命取**本局生命**（`bossInfoDict[].bloodDataDict[mode]`），不乘加成系数 —— 那张表
 * 明确把领袖排除在外（ADR-0041）。查不到的一格给 `null`，由调用方写「—」。
 *
 * 白值先吃**关卡覆盖**（ADR-0205）：`h07_08` / `h08_04` 把乌萨斯突击者队长生命覆盖成 24000、
 * 数值模板关卡把萨卡兹子裔攻击下调 —— 不覆盖就会把这几只当成异常（也是 `[enemy-stat]` 里
 * 那批「和图鉴对不上」的真正原因）。
 *
 * 回合要**传进来**而不是读 `roundScale`：内存读数那个回合可能与记录板选中的回合不同
 * （用户翻别的回合看成员时），拿错的倍率比数就是假异常；关卡覆盖也跟着那个回合的关卡走。
 */
function predictedStatsOf(enemyId: string, round: number): EnemyStatPredicted | null {
  const lv = enemyFile.value?.enemies?.[enemyId]?.levels?.[0];
  const over = overrideAt(enemyId, round);
  const st = scaledStats(lv, scaleAtRound(round), over?.stats ?? null);
  const blood = bossBloodOf(enemyId);
  if (!lv && blood === null) return null;
  return {
    hp: blood ?? st?.hp ?? (lv ? Math.round(lv.maxHp) : null),
    atk: st?.atk ?? (lv ? Math.round(lv.atk) : null),
    def: st?.def ?? (lv ? Math.round(lv.def) : null),
    res: st?.res ?? (lv ? Math.round(lv.magicResistance) : null),
  };
}

/**
 * 一张卡上的四维（**加成后**），只画预测值；**内存读数不上屏**（ADR-0101）。
 *
 * 悬停里保留「白值 × 倍数 / 口径」——那仍是这张卡的来源说明，和内存无关；
 * 白值被关卡覆盖时写「覆盖 生命 24000（关卡 h07_08；图鉴 10000）」（ADR-0205）。
 */
function statCellsOf(enemyId: string): { k: string; v: string; tip: string }[] {
  const lv = enemyFile.value?.enemies?.[enemyId]?.levels?.[0];
  const sc = roundScale.value;
  const over = overrideAt(enemyId, run.value.round);
  const pred = predictedStatsOf(enemyId, run.value.round);
  // 数字按**实况窗统一口径**收（ADR-0103）：万位以上写 `2.32w`，原值缀在悬停末尾
  const cell = (k: string, v: number | null | undefined, tip: string) => {
    if (v == null) return { k, v: "—", tip };
    const short = compactStat(v);
    const full = short === String(v) ? tip : tip ? `${tip} = ${v}` : String(v);
    return { k, v: short, tip: full };
  };
  return [
    cell(
      "生命",
      pred?.hp,
      bossBloodOf(enemyId) !== null
        ? `本局生命（${sc?.tier ?? "本模式"}模拟）；图鉴 ${lv?.maxHp ?? "?"}`
        : lv
          ? `${baseStatText(lv, "hp", "生命", over)} × ${fmtMul(sc?.hp ?? 1)} · ${scaleSourceLabel(sc)}`
          : "",
    ),
    cell(
      "攻击",
      pred?.atk,
      lv ? `${baseStatText(lv, "atk", "攻击", over)} × ${fmtMul(sc?.atk ?? 1)} · ${scaleSourceLabel(sc)}` : "",
    ),
    cell("防御", pred?.def, lv ? `${baseStatText(lv, "def", "防御", over)}（模式/回合加成表里没有防御）` : ""),
    cell("法抗", pred?.res, lv ? `${baseStatText(lv, "res", "法抗", over)}（模式/回合加成表里没有法抗）` : ""),
  ];
}

/** 出怪卡 / 首领卡上那枚「覆盖」标的来源（没有覆盖就是 `null`，模板不画） */
function cardOverrideOf(enemyId: string): EnemyOverride | null {
  return overrideAt(enemyId, run.value.round);
}

/**
 * 内存四维读数**只报异常**（ADR-0101）：采样线程照旧跑，但卡面上不再显示读数 ——
 * 对得上就是没信息量；对不上（读数不成立 / 和图鉴 × 加成差得多）才写一行 `app.log`。
 *
 * 同一 `(回合, 敌人, 哪几格)` 只写一次：采样 2.5 s 一拍，读数每拍抖 1 点就刷屏了。
 */
const statAnomalyLogged = new Set<string>();
watch(
  () => [live.value?.enemyStatsRound ?? 0, live.value?.enemyStats ?? [], enemyFile.value] as const,
  ([round, list]) => {
    // 两个窗口都挂载、都收 `rounds-update`：只让实况窗报，不然同一只敌人会在 app.log 里写两遍
    if (!IS_LIVE) return;
    // 图鉴还没读到就别比：那时每一只都会报「图鉴里没有这只」，全是假异常
    if (!round || !list.length || !enemyFile.value) return;
    for (const s of list) {
      const found = enemyStatAnomalyOf(
        s,
        round,
        nameOf(s.enemyId),
        predictedStatsOf(s.enemyId, round),
      );
      for (const a of found) {
        if (statAnomalyLogged.has(a.key)) continue;
        statAnomalyLogged.add(a.key);
        api.logMark(a.line);
      }
    }
  },
  { immediate: true },
);

/**
 * 头像文件缺失的干员（`charId`）。用户 2026-12-06：「玩家自带的棋子好像识别不出来」——
 * 自选（DIY）棋子补出真实干员之后，那个干员可能不在本模式的棋子池里（`public/avatar` 只收 158 张），
 * `<img>` 会 404。**404 就退回文字**，不把破图标摆上屏（ADR-0115）。
 */
const badAvatars = ref<Set<string>>(new Set());
function markAvatarMissing(charId: string) {
  if (badAvatars.value.has(charId)) return;
  const next = new Set(badAvatars.value);
  next.add(charId);
  badAvatars.value = next;
}
/** 没有头像时那一格写什么：名字的前两个字符；还是裸 id（名字没查到）就写 `?` */
function unitInitial(name: string): string {
  const s = (name ?? "").trim();
  if (!s || /^(chess|char|trap)_/.test(s)) return "?";
  return s.slice(0, 2);
}

/**
 * 记录板上一格棋子的悬停：名字 + 阶数 + 类型（装备 / 法术）+ **上阵 / 备战区 / 未装备** + 精锐。
 *
 * 为什么把状态写进悬停：干员分成两排画，但没有文字说明时容易被当成「画重了」；
 * 站位本身是游戏内部的网格坐标（`262152` 这种），对人没有意义，所以只报状态、不报数字。
 */
function recChessFaceTip(c: RecChessView): string {
  const parts = [c.name];
  if (c.tier) parts.push(`${c.tier}阶`);
  if (c.item) parts.push(chessKindLabel(c.kind));
  if (!c.item && c.golden) parts.push("精锐");
  if (!c.item && c.posKnown) parts.push(c.pos > 0 ? "上阵" : "备战区");
  if (c.item) {
    parts.push(
      c.carrier > 0
        ? `装备在 ${c.carrierName ?? `干员 ${c.carrier}`}`
        : "未装备",
    );
  }
  return parts.join(" · ");
}

/**
 * 一回合的**三排**（ADR-0107）：布阵（上阵的干员）/ 未装备（没装上的道具）/ 备战区（`pos <= 0` 的干员）。
 *
 * 干员用的都是同一套「干员块 + 装备栏」（内核 `fieldGroupsOf`）—— 上阵与否只差位置，画法不另起一套；
 * 道具跟着载体走（`splitChess`），所以备战区的干员身上也有自己的装备栏。
 * **没装上的道具单独一排、放在备战区干员上方**（用户 2026-12-06：「没有装上的装备单独一栏，
 * 放在备战区干员上方」）—— 混在干员块里会看成「这也上场了」。
 * 空的一排不画；布阵永远画（空着给一个 `—`）。
 */
function recLineupRows(r: RecRoundView) {
  const field = fieldGroupsOf(r.field);
  const rows = [
    {
      key: "field",
      label: "布阵",
      units: field.units,
      idle: field.idle,
      empty: !field.units.length && !field.idle.length,
    },
  ];
  const bench = fieldGroupsOf(r.bench);
  if (bench.idle.length) {
    rows.push({ key: "idle", label: "未装备", units: [], idle: bench.idle, empty: false });
  }
  if (bench.units.length) {
    rows.push({ key: "bench", label: "备战区", units: bench.units, idle: [], empty: false });
  }
  return rows;
}

/** 卡片悬停：名字 + 只数来源 + 这一类的身份（特训 / 精英 / 普通 / 首领） */
/**
 * 卡片上那个 ×N 的来源说明（悬停用）。
 *
 * 公式和内存**对得上**就直说；对不上时把两个数都写出来（用户要求「内存中的数量段可以不用，
 * 或用于验证」—— 那就把它当对照值摆出来，而不是悄悄丢掉）。
 */
function countSourceOf(card: StatusCard): string {
  if (card.src === "live") return `内存实测 ×${card.liveCount}`;
  if (card.liveCount !== null && card.liveCount !== card.count) {
    return `公式 ×${card.count}；内存读到 ×${card.liveCount}`;
  }
  return `公式 ×${card.count}`;
}

/** 卡片形态 → 人话（短名；悬停与「内存转储」共用一份，别各写一套） */
function cardKindTextOf(kind: StatusCard["kind"]): string {
  if (kind === "special") return "特训";
  if (kind === "boss") return "首领";
  if (kind === "elite") return "精英";
  if (kind === "normal") return "普通";
  return "其他";
}

function cardTitle(card: StatusCard): string {
  const kindText = card.kind === "special" ? "特训敌人" : cardKindTextOf(card.kind);
  return `${nameOf(card.id)}（${kindText}）：本回合 ×${card.count}\n${countSourceOf(card)}`;
}

/**
 * 「内存转储（临时）」那一段文本（ADR-0049）：口径全在 `hudDebug.dumpOf`，
 * 这里只把界面已经算好的派生值（模式名 / 实机状态行 / 出怪卡片 / id → 人话）交过去。
 *
 * 为什么让它吃「界面算好的卡片」而不是自己再算一遍：卡片上的 ×N 有公式 / 内存两套来源，
 * 界面上显示的是哪一套、内存那一套是多少 —— 正是要看的证据，重算一遍就又对不上了。
 */
/**
 * 本回合悬赏怪会加几只 —— 用户 2026-11-25 的玩法口径：
 * 「R3/4 都是加一只怪，R9 是加一个小 boss，R11 可能加一只也可能不加。」
 * 表在 `mapModel.bountyExtraOfRound`（不在悬赏档就返回 null）。
 */
const selfExpectedNow = computed(() => bountyExtraOfRound(run.value.round));

/**
 * 转储里那几行相机 / 相位（ADR-0139）：档位、相位、判定来源、位姿与读数年龄。
 *
 * 为什么不让 `dumpOf` 自己去算：判定只有 `phaseDecision()` 一份，转储只负责把它和原始读数
 * 摆出来；两边各算一遍迟早会对不上（这一步以前就吃过亏）。
 */
const cameraDump = computed(() => {
  if (!cameraReadDone.value) return null;
  const d = phaseDecision();
  return {
    posType: cameraPosType.value,
    posTypeName: posTypeLabel(cameraPosType.value),
    phase: d.phase,
    from: d.from,
    pose: cameraPose.value,
    ageMs: cameraAge.value,
    staleMs: CAM_STALE_MS,
  };
});

const debugText = computed(() =>
  dumpOf({
    live: live.value,
    now: nowMs.value,
    mode: statusHead.value.mode,
    head: [statusHead.value.mode, statusHead.value.round, statusHead.value.phase, statusHead.value.countdown].join(
      " · ",
    ),
    statusText: statusView.value?.text ?? "",
    cards: statusCards.value.map((c) => ({
      name: nameOf(c.id),
      kind: cardKindTextOf(c.kind),
      count: c.count,
      liveCount: c.liveCount,
      src: c.src,
    })),
    look: recLook.value,
    chess: chessResolver.value,
    selfExpected: selfExpectedNow.value ?? undefined,
    battlefield: {
      no: battlefieldNo.value,
      label: battlefieldLabel.value,
      source: battlefieldFromNet.value
        ? "net"
        : battlefieldFromMemory.value
          ? "memory"
          : battlefieldNo.value
            ? "record"
            : null,
      ocrNo: battlefieldOcrNo.value,
    },
    // 网络旁路（ADR-0059）：`300` 那批开局常量——和上面「本局场景」（内存）分开写
    net: net.value,
    // 调不通时的原因（老后端没重编 / 浏览器预览）：不写出来就分不清「没抓到」和「没这条命令」
    netError: netError.value ?? undefined,
    // 相机 / 相位（ADR-0139）：覆盖层这一帧用哪张单应、凭什么定的
    camera: cameraDump.value,
  }),
);
/** 块头那行小字：这段文本多少行 */
const dbgMeta = computed(() => `${debugText.value.split("\n").length} 行`);
const dbgPre = ref<HTMLElement | null>(null);
const dbgCopied = ref(false);
const dbgCopyTip = "复制整段文本";
/**
 * 复制整段转储。
 *
 * WebView 里 `navigator.clipboard` 不一定给权限，所以**必须有退路**：失败就把 pre 整段选中
 * —— 用户按 Ctrl+C 一样拿到，而不是点了「复制」什么都没发生。
 */
async function copyDump() {
  const text = debugText.value;
  try {
    await navigator.clipboard.writeText(text);
    dbgCopied.value = true;
  } catch {
    const pre = dbgPre.value;
    if (pre) {
      const range = document.createRange();
      range.selectNodeContents(pre);
      const sel = window.getSelection();
      sel?.removeAllRanges();
      sel?.addRange(range);
    }
    dbgCopied.value = false;
  }
  window.setTimeout(() => (dbgCopied.value = false), 1500);
}

/**
 * 盟约层数探针（ADR-0047 §3.3）。
 *
 * 客户端 `GarrisonBond` 那四个槽里只有**人数**（`stack` 键名沿用旧口径）、「人数达标」和
 * `isActive`；真层数在服务端那份 `AutoChessBattlePreparationStatus.bonds` 的 `stackCnt` 上
 * （同一条还有 `stackTmpCnt` / `charCnt` / `isActive`，共五个槽）。Rust 侧每拍攒一份
 * （按回合留首拍 / 末拍），这里点一下拉出来，用盟约表把 `bondIdentifier` 翻成名字。
 */
const prepProbe = ref<PrepBondProbe | null>(null);
const prepProbeErr = ref("");
const prepProbeBusy = ref(false);
const prepProbeTip =
  "读服务端那份 prep 条目的 bonds（stackCnt = 真层数）：整局每拍攒着，打完一局再点也能看到";
const prepProbeText = computed(() => {
  if (prepProbeErr.value) return prepProbeErr.value;
  const p = prepProbe.value;
  if (!p) return "";
  const byIdent = new Map(bonds.value.map((b) => [b.identifier, b]));
  const nameOfIdent = (id: number) => byIdent.get(id)?.name ?? `#${id}`;
  const line = (e: PrepBondEntry) =>
    `${nameOfIdent(e.id)} ${e.stack}${e.tmp ? `+${e.tmp}` : ""} 层 / ${e.chars} 人${e.active ? " 激活" : ""}`;
  const rows = p.rows.slice(-40).map((r) => {
    const first = r.first.filter((e) => e.stack > 0 || e.chars > 0).map(line).join("  ");
    const last = r.last.filter((e) => e.stack > 0 || e.chars > 0).map(line).join("  ");
    const same = first === last ? "（首末同）" : "";
    return `R${r.round} P${r.uid} @+${r.slot.toString(16)}${same}\n  首 ${first || "—"}\n  末 ${last || "—"}`;
  });
  return [`扫 ${p.ticks} 拍 · 命中 ${p.hits} · ${p.why}`, ...rows].join("\n");
});
async function runPrepProbe() {
  prepProbeBusy.value = true;
  prepProbeErr.value = "";
  try {
    prepProbe.value = await api.prepBondsProbe();
  } catch (e) {
    prepProbeErr.value = `探针调不通：${String(e)}`;
  } finally {
    prepProbeBusy.value = false;
  }
}

/**
 * **内存扫描的开关不在前端**（ADR-0060）。
 *
 * 用户 2026-11-27：「我想将启动内存扫描的按钮去了，hud打开后，抓到新对局的300包后，自动开启
 * 内存扫描，对局结束后，自动关闭。」开关由 Rust 的 `netsniff::spawn_auto` 一条编排线程决定
 * （抓到本局 `300` → `memrounds::start`；对局结束 → `memrounds::stop`）。
 *
 * 早先那颗「启动 / 扫描中」按钮已经删掉（ADR-0052 的旧口径）。为什么不留在前端做：
 * 七个 HUD 窗口都会挂载 `HudApp`，前端判就是七份同时触发 `rounds_start`，而新一局必须
 * `force = true` 强制重扫 5 GB —— 七份就是七次全扫。`rounds_start` / `rounds_stop` 两条
 * 命令还留着，是排查入口（探针脚本会用），UI 不调。
 */

/** 拉一次识别状态（挂载时 / HUD 每次打开时）。失败 = 老后端或浏览器预览，整块安静地不出现 */
async function syncLive() {
  try {
    live.value = await api.roundsState();
  } catch {
    /* 没有这条命令 */
  }
}

// ---------------------------------------------------------------------------
// 网络旁路（ADR-0059）：`300` 那批「开局常量」
//
// 为什么单独存一份、不并进 `LiveRounds`：它来自网卡而不是游戏内存，Rust 侧是两条互不依赖的
// 线程 —— 内存读失败（没提权 / 锚点没找到 / 刚进局还没建表）时这一份照样有值。
// ---------------------------------------------------------------------------

// `net` / `netScene` / `netBounty` 都声明在别处：`net` 与 `netScene` 在记录块那边（`chessResolver` 先用到，
// 见那一节的注释），`netBounty` 在悬赏块上面。

/** 上一份抓包对局的种子；变了 = 换局，上一局的悬赏候选要清掉 */
const netSeed = ref(0);

/** 最近一次拉状态失败的原因（`null` = 没失败）。用来区分「命令不存在」和「抓包没起」 */
const netError = ref<string | null>(null);
/** 上次「自动拉起来」的时刻（毫秒）：线程意外退出时重开，但 30 秒内不重复试 */
let netRestartAt = 0;

/** 拉一次抓包状态。失败 = 老后端（没重编）/ 浏览器预览 —— 原因要留下来，别只写「还没接上」 */
async function syncNet() {
  try {
    net.value = await api.netState();
    netError.value = null;
    const e = net.value?.stats.lastError;
    // 线程**意外退出**（running=false 且没有错误）就自己拉起来。一局 40 分钟，
    // 中途挂掉没人管的话剩下的时间全白等；30 秒冷却防止一直失败时空转。
    if (net.value && !net.value.running && !e && Date.now() - netRestartAt > 30_000) {
      netRestartAt = Date.now();
      void startNet();
    }
  } catch (e) {
    netError.value = errText(e);
  }
}

// ---------------------------------------------------------------------------
// 诊断：**802 到了但看板没填**时，一眼看出断在哪一层（2026-12-12 用户报「匹配到人时没有 boss / 盟约，
// 几乎进对局才出来」）。抓包那份 `scene` 一变就写一行 `[net]`：`none` → `match-802|boss_1|…` 出现得
// 早、而 `[run]` 还空着 = 前端没把这份并进 HudRun；直到 300 之后才出现 `match-802` = 抓包那份没上来。
// ---------------------------------------------------------------------------
let lastNetKey = "";
watch(
  netScene,
  (sc) => {
    const key = sc
      ? `${sc.src}|${sc.bossId || "-"}|${sc.stageId || "-"}|bans=${sc.bannedBonds.length}` +
        `|types=${sc.enemyTypes.length}|seed=${sc.stageSeed}`
      : "none";
    if (key === lastNetKey) return;
    lastNetKey = key;
    void api.logMark(`[net] ${GROUP} scene ${key}${netError.value ? ` err=${netError.value}` : ""}`);
  },
  { immediate: true },
);
watch(
  () =>
    `${run.value.bossId ?? "-"}|bans=${run.value.bannedBonds.length}|field=${run.value.battlefieldNo ?? "-"}`,
  (k, p) => {
    if (k !== p) void api.logMark(`[run] ${GROUP} ${k}`);
  },
);
watch(netError, (e) => {
  if (e) void api.logMark(`[net] ${GROUP} 拉状态失败：${e}`);
});

/**
 * 开抓包并拉一次状态。
 *
 * 为什么在 HUD **打开**时就开、而不是等用户点「启动」：`300` 只在进局 / 重连那一刻发一次，
 * 等用户想起来点启动时那帧早就过去了。抓包本身很轻（只收本机包，不碰游戏进程）。
 */
async function startNet() {
  try {
    net.value = await api.netStart();
    netError.value = null;
  } catch (e) {
    netError.value = errText(e);
  }
}

/**
 * 这局结束了（采集端发现 6101 断开 / 长时间无包）→ 清 `HudRun` 里那批「本局字段」。
 *
 * 为什么必须清：`HudRun` 是**持久化**的（存进 config），不清就会一直显示上一局的首领 /
 * 战场 / 3 类 / 禁用盟约 —— 用户 2026-11-27 当场发现「没开局 HUD 还有数据」。
 *
 * `endedAt` 只在局结束后存在；新一局抓到 `300` 时采集端会把 `ended.json` 删掉，
 * 所以正常对局期间不会误清。
 */
watch(
  () => net.value?.endedAt ?? 0,
  (at) => {
    if (!at) return;
    const cur = run.value;
    const dirty =
      cur.bossId !== null ||
      cur.battlefieldNo !== null ||
      cur.enemyTypes.length > 0 ||
      cur.bannedBonds.length > 0;
    if (!dirty) return; // 已经是空的，别写盘
    void api.logMark(`[run] ${GROUP} 清场（endedAt=${at}）`);
    run.value = emptyHudRun();
    persist("清场-endedAt");
  },
);

/**
 * **一局结束就清场**（用户 2026-11-26：「记录板一起清，records 也清」→
 * 「打完结算了，hud 的游戏状态还显示首领战」）。
 *
 * 信号用 Rust 的 `endedSeq`（只增不减），**不是** `phase === "done"`：`phase` 可能一直是 `done`
 * （上一局结束后没点启动），那时再结束一局不产生变化，靠 phase 会漏清一次 —— 屏上就会留着
 * 上一局的首领 / 3 类 / 战场 / 悬赏候选，看起来像「还在首领战」。
 *
 * Rust 侧清的是**内存快照**（排期 / 阶段 / 场景 / 悬赏 / 战场 / 记录 / 四维采样），
 * 这里清的是**手动记录板**（`HudRun`），两边缺一不可。
 */
watch(
  () => live.value?.endedSeq ?? 0,
  (n, prev) => {
    if (!n || n === prev) return;
    void api.logMark(`[run] ${GROUP} 清场（endedSeq ${prev}→${n}）`);
    run.value = emptyHudRun();
    persist("清场-endedSeq");
    detailId.value = null;
    expandedType.value = null;
    netSeed.value = 0;
  },
);

/**
 * 战力口径（与地图页同一套，见 `docs/research/出怪与商店_客户端机制定案.md` §2/§3）：
 * 战力 = maxHp×1 + atk×5 + def×3 + 法抗×3；有效战力 = 战力 ÷ `enemyBattleEffectivenessFactor`。
 */
const powerFactors = computed<PowerFactors>(() => {
  const c = acEnemies.value?.constEnemyFactors;
  return {
    maxHp: c?.enemyMaxHpFactor ?? DEFAULT_POWER_FACTORS.maxHp,
    atk: c?.enemyAtkFactor ?? DEFAULT_POWER_FACTORS.atk,
    def: c?.enemyDefFactor ?? DEFAULT_POWER_FACTORS.def,
    magicResistance: c?.enemyMagicResistanceFactor ?? DEFAULT_POWER_FACTORS.magicResistance,
  };
});

function effectivePowerOf(enemyId: string): number | null {
  return enemyEffectivePower(
    enemyFile.value?.enemies?.[enemyId]?.levels?.[0] ?? null,
    acEnemies.value?.enemyBattleEffectivenessFactor?.[enemyId] ?? 1,
    powerFactors.value,
  );
}

/** 逐槽夹取区间（`constEnemyFactors`；缺数据用出厂值） */
const replacedRange = computed(() => ({
  min: acEnemies.value?.constEnemyFactors?.minReplacedEnemyCount ?? DEFAULT_REPLACED_COUNT_RANGE.min,
  max: acEnemies.value?.constEnemyFactors?.maxReplacedEnemyCount ?? DEFAULT_REPLACED_COUNT_RANGE.max,
}));

/**
 * 这只怪**本回合**的只数：战力公式算（和地图页「特训敌人」面板同一个内核函数）。
 *
 * 用户 2026-11-24：「出怪卡片有之前根据战斗力计算的数量，只要知道类型，应该就能找到实际出怪数量，
 * 内存中的数量段可以不用，或用于验证」—— 所以卡片上的 ×N 用这个；内存那份只用来对账。
 */
function predictedOf(enemyId: string, kind: SlotKind): number | null {
  const m = motionOf(enemyId);
  if (!m) return null;
  return predictedRoundCount(
    roundLevel.value,
    kind,
    m,
    effectivePowerOf(enemyId),
    replacedRange.value,
    effectivePowerOf,
  );
}

/**
 * 出怪卡上的「攻击性」（ADR-0170）：远程带攻击半径 —— `远程(1.7) 法术`、`近战 物理`。
 *
 * 用户 2026-12-11：「出怪卡的战斗力去了。改成显示该怪的攻击性，如果是远程则显示其攻击半径。」
 * 取图鉴（`enemies.json`）的基准级别（`levels[0]`）：`applyWay` + `rangeRadius` + `damageType`；
 * 图鉴里没有这只怪就写 `—`，不拿战力 / 估算值顶。
 */
function attackStyleTextOf(enemyId: string): string {
  const e = enemyFile.value?.enemies?.[enemyId];
  if (!e || !e.levels?.length) return "—";
  return attackStyleOf(e, baseLevel(e));
}

/** 该敌人的机动（`autochess_enemy_motion.json`；未知 → null，`×N` 显示 `?`） */
function motionOf(enemyId: string): WaveMotion | null {
  return motions.value[enemyId]?.motion ?? null;
}

/**
 * 这只怪飞不飞 —— **查图鉴**（`enemies.json` 的 level 0 `motion`），不看卡名、也不看特训机动表。
 *
 * 为什么不能用 `motionOf`：那张表只收特训随机池的 179 个 key，悬赏怪根本不在里面
 * （`enemy_1041_lazerd_2` 这类只有图鉴里有）。卡名也不可信：写着「悬赏·飞行」的吉兆飞鳞其实
 * 是 `WALK`（ADR-0037 §6d）。返回 `null` = 图鉴里没写，界面上写「机动?」，不猜。
 */
function flyOf(enemyId: string): boolean | null {
  const m = enemyFile.value?.enemies?.[enemyId]?.levels?.[0]?.motion;
  return m === "FLY" ? true : m === "WALK" ? false : null;
}

/** 图鉴 index（头像左上角角标；缺席就留空） */
function indexOf(enemyId: string): string {
  return enemyFile.value?.enemies?.[enemyId]?.index ?? "";
}


/**
 * 展开那一类的**随机组**（内核 `rosterOf`）—— **只给详情卡判形态用**，不再画成行：
 * 「这一颗头像是特训 / 附带普通 / 附带精英」决定它替换哪一类模板槽位，进而决定路线号。
 * 平铺网格的数据源是 `dexEnemies`（图鉴口径，比随机组更全）。
 */
const expandedRoster = computed(() =>
  expandedType.value ? rosterOf(acEnemies.value, expandedType.value, indexOf) : null,
);

// ---- 详情卡里的路线：**只有飞行敌人**，点哪个看哪个，一条路线一行、可单独显隐 ----
//
// 两版口径的合并结果（用户 2026-11-21）：
//   先：「飞行敌人点击后，详情面板下方显示该组所有敌人的路径，原来的地图按钮不需要了」；
//   后：「只有飞行敌人要路线图，其他敌人不需要」「路线改成点了那个敌人就显示该敌人的所有路线，
//        每个路线分开，并且可以切换显示/隐藏」。
// 于是：地面敌人一条都不画（一行说明打发）；飞行敌人按**它自己**的「机动·形态」取路线号，
// 一条路线一行、一行一个显隐开关。画法沿用地图页：
//   地面 = 沿地形逐段走（`findGroundPath`，不是把两个航点直连，直连会横穿整块棋盘）；
//   飞行 = 按航点直连 + 虚线；传送段不画线（地图页同口径）。

/**
 * 一条**看得见的线**一个颜色：同时画两三条飞行入场线时要能两两分开。
 * 不再按「形态」上色（特训橙 / 普通绿 / 精英红）：一次只显示**一个敌人**，形态是固定的，
 * 那个颜色分不出「路线 4 和路线 8」—— 而现在要分的正是这个。
 */
const ROUTE_COLORS = ["#ff9e38", "#4fb0ff", "#e05656", "#5bc98a", "#b885f2", "#ffd166", "#5ee0d8", "#f07ac0"];
/** 障碍表（`map_obstacles.json`）在 act3 是空的（旧 19×21 坐标已失效），所以传空集 */
const HUD_BLOCKED: ReadonlySet<number> = new Set<number>();

interface RouteStroke {
  key: string;
  /** **格子坐标**（col/row）。画的时候再决定是网格像素还是实机图透视后的像素 */
  points: RoutePoint[];
}
/** 图例与画面上的**一条线**：同一几何的多条路线合并成一行（`routeIndices` 通常只有 1 个）。 */
interface DetailRoute {
  /** 稳定键（`r4` / `r4-5` / `boss-r1`）：显隐状态按它存 */
  key: string;
  /** 这一行代表的路线号（`level.routes[]` 的下标；几何完全相同时会有多个） */
  routeIndices: number[];
  /** 「路线 4」/「路线 4 / 5」 */
  label: string;
  /** 这条属于谁：「飞行 · 普通」/「首领」 */
  sub: string;
  color: string;
  motion: WaveMotion | null;
  strokes: RouteStroke[];
  /** 不动的路线（首领常这样：`start === end`、一个 MOVE 都没有）→ 画成一枚点，标出它站在哪 */
  markers: RoutePoint[];
}

/**
 * 本回合**飞行悬赏怪**会走的那条路线（`level.routes[]` 下标）；不出的回合 / 没有关卡数据 = null。
 *
 * 用户 2026-11-22：「3，4，9，11 回合可能出现的飞行悬赏怪的路线如何确定？」—— 答案在内核
 * `mapModel.bountyHostRoute`：悬赏怪挂到本关模板里**第一条同机动的普通槽位动作**上（飞行 =
 * `enemy_1005_yokai`），继承它的 `routeIndex`。所以它是一条**固定的**线，与具体是哪只飞行怪无关：
 * 回合 3 → 路线 2、回合 4 → 路线 4、回合 11 → 路线 11（都在 5×9 棋盘的下门）。
 * 回合 9 那一档的 24 条 boss 悬赏全是地面，**没有飞行悬赏**（用户实机确认），所以不画。
 */
const bountyFlyRoute = computed<number | null>(() => {
  if (!hasFlyingBounty(run.value.round)) return null;
  return bountyHostRoute(roundLevel.value, "FLY");
});

/** 一条路线 → 折线（地面沿地形、飞行直连；传送段跳过）。点保持**格子坐标**。 */
function strokesOf(route: NormalizedRoute, key: string, motion: WaveMotion): RouteStroke[] {  const level = roundLevel.value;
  if (!level) return [];
  const out: RouteStroke[] = [];
  routeLegs(route).forEach((leg, i) => {
    if (leg.kind === "TELEPORT") return;
    if (leg.from.row === leg.to.row && leg.from.col === leg.to.col) return;
    const k = `${key}-${i}`;
    if (motion === "FLY") {
      out.push({ key: k, points: [{ ...leg.from }, { ...leg.to }] });
      return;
    }
    const path = findGroundPath(level, leg.from, leg.to, HUD_BLOCKED);
    // 这一段在当前棋盘上走不通（罕见）：照旧直连，好过整条线消失
    out.push({
      key: k,
      points: path && path.length >= 2 ? path.map((p) => ({ ...p })) : [{ ...leg.from }, { ...leg.to }],
    });
  });
  return out;
}

/**
 * 路线号 → **一条一条**的线（一条一行，颜色按顺序取调色板）。
 *
 * 同一几何的路线合并成一行：回合 4 的路线 4 与 5 在数据里**逐点相同**（`.dev/probe_route_wp.mjs`
 * 复算），分开画只会让后一条把前一条完全盖住，图例上还标着两种颜色 —— 看着像有两层，其实只有一层。
 * 合并后那行写「路线 4 / 5」，显隐开关管这一整条线。越界的路线号（`resolveRouteByIndex` 给 null）跳过。
 */
function routeRows(
  level: MapLevel,
  indices: readonly number[],
  sub: string,
  prefix = "",
  colorOffset = 0,
): DetailRoute[] {
  type Group = { indices: number[]; motion: WaveMotion; strokes: RouteStroke[] };
  const groups = new Map<string, Group>();
  for (const i of indices) {
    const r = resolveRouteByIndex(level, i);
    if (!r) continue;
    // 这一条**自己**的机动：画法（直连虚线 / 沿地形）按路线的 `motionMode` 走，不按敌人的
    const motion: WaveMotion = r.motionMode === "FLY" ? "FLY" : "WALK";
    const strokes = strokesOf(r, `${prefix}r${i}`, motion);
    const sig = JSON.stringify(strokes.map((s) => s.points.map((p) => [p.col, p.row])));
    const hit = groups.get(sig);
    if (hit) hit.indices.push(i);
    else groups.set(sig, { indices: [i], motion, strokes });
  }
  return [...groups.values()].map((g, j) => {
    // 一动不动的路线（首领常这样：`start === end`、一个 MOVE 都没有，如 h07_04 的路线 8）：
    // 画成一枚点，标出它出生就站在哪 —— 这比「一行 0 段、图上什么都没有」有用得多。
    const still = g.strokes.length ? null : resolveRouteByIndex(level, g.indices[0]);
    const at = still?.start ?? still?.end ?? null;
    return {
      key: `${prefix}r${g.indices.join("-")}`,
      routeIndices: g.indices,
      label: `路线 ${g.indices.join(" / ")}`,
      sub,
      color: ROUTE_COLORS[(colorOffset + j) % ROUTE_COLORS.length],
      motion: g.motion,
      strokes: g.strokes,
      markers: at ? [{ ...at }] : [],
    };
  });
}

/**
 * 首领那枚：本回合它自己的出场路线（`waveRoleOf === "boss"`，含同盟分支），一条路线一行。
 * 它**不走**「只有飞行才画」那条：首领只有一个身份，路线就是它自己的那几行 spawn，
 * 而首领关（14/15）的实机图还标不出来（`STAGE_DRAWABLE_FIELD_INDEX`），网格上再不画就什么都不剩了。
 */
function bossRoutes(level: MapLevel): DetailRoute[] {
  const bossEnemyId = run.value.bossId
    ? acEnemies.value?.bossEnemyMap?.[run.value.bossId]?.enemyId ?? null
    : null;
  if (!bossEnemyId) return [];
  const seen = new Set<number>();
  for (const s of level.spawns) {
    if (waveRoleOf(s.enemy, bossEnemyId, true) !== "boss") continue;
    if (s.routeIndex >= 0) seen.add(s.routeIndex);
  }
  return routeRows(level, [...seen].sort((a, b) => a - b), "首领", "boss-");
}

/** 详情当前落在哪一组（展开面板里的一行）；点 Boss 那枚不属于任何组 */
const detailRow = computed<RosterRow | null>(() => {
  const id = detailId.value;
  const r = expandedRoster.value;
  if (!id || !r) return null;
  return r.rows.find((row) => row.cells.some((c) => c.id === id)) ?? null;
});

/**
 * 被点的那**一颗**头像：它是「特训 / 附带普通 / 附带精英」里的哪一种，决定它替换哪一类模板槽位
 * （`飞行·普通` 这种），也就是它可能走哪几条路线。
 */
const detailCell = computed<RosterCell | null>(() => {
  const id = detailId.value;
  const row = detailRow.value;
  if (!id || !row) return null;
  return row.cells.find((c) => c.id === id) ?? null;
});

/**
 * 点开的是不是**本局**首领（`run.bossId`，不是本回合的首领）。
 * 普通回合里点 Boss 那枚也是它 —— 但普通回合的关卡里没有首领的 spawn 行，所以路线会是空的，
 * 说明文字要把这件事讲出来（见 `detailRouteNote`），不能留白。
 */
function isBossEnemy(enemyId: string): boolean {
  const bossEnemyId = run.value.bossId
    ? acEnemies.value?.bossEnemyMap?.[run.value.bossId]?.enemyId ?? null
    : null;
  return !!bossEnemyId && enemyId === bossEnemyId;
}
const detailIsBoss = computed(() => {
  const id = detailId.value;
  return !!id && isBossEnemy(id);
});

/**
 * 详情里这张是不是「这一屏的悬赏候选之一」。
 *
 * 悬赏怪**不在随机组里**（它由机变 / 策略追加），所以没有 roster cell —— 按 cell 算路线的老逻辑
 * 到这儿就是空。用户 2026-11-23：「飞行敌人，点击显示路线」→ 悬赏卡点开时改走「宿主动作那条线」
 * （`bountyHostRoute`，同一回合所有飞行悬赏共用一条，见 ADR-0037 §6d）。
 */
function isBountyEnemy(enemyId: string): boolean {
  return (
    bountyNow.value.some((o) => o.enemyId === enemyId) ||
    bountyOffer.value.some((o) => o.entry.enemyId === enemyId) ||
    // 选卡阶段收掉之后，自己选的那张只剩 `bountyMine` —— 它同样是悬赏怪，
    // 飞行的那只也要能在游戏画面上画路线（ADR-0071）。
    bountyMine.value.some((m) => m.entry.enemyId === enemyId)
  );
}
const detailIsBounty = computed(() => {
  const id = detailId.value;
  return !!id && isBountyEnemy(id);
});

/**
 * 详情卡要不要有「本回合路线」这一块：**只有飞行敌人**（用户 2026-11-21 第二版：「除了飞行敌人，
 * 其他敌人本回合路线这一块直接去掉」）。地面 / 机动未知 → 连标题、标定按钮一起不渲染，
 * 详情卡只剩敌情与描述 —— 「写了原因也算一块」，那样点击地面敌人还是会看到一块空壳。
 * 首领那枚仍然有（它单独一条路，见 `bossRoutes`）。
 */
const detailRouteVisible = computed(() => {
  // 图鉴里点开的详情：**一律不画路线**（用户 2026-11-24：「图鉴里不需要飞行路线」）
  if (detailFrom.value === "dex") return false;
  if (detailIsBoss.value) return true;
  // 悬赏怪：只有**飞行**那一只有路线（地面敌人的路线用户明确不要）
  if (detailIsBounty.value) return flyOf(detailId.value ?? "") === true;
  const id = detailId.value;
  if (!id) return false;
  return needsRouteMap(motionOf(id)) && detailKindOf(id) !== null;
});

/**
 * 点开的这个敌人属于哪一类槽位（决定它替换哪些模板槽位 → 走哪几条路线）。
 *
 * 先看**展开着**的那一类面板（用户正看着它），再看**当前回合这一类**的全量面板 ——
 * 「游戏状态」的卡片不要求先展开某一类，2026-11-24 之前只认前者，于是从卡片点开的
 * 飞行敌人根本出不来路线块（用户实测：「飞行敌人的路线呢」）。
 */
function detailKindOf(id: string): SlotKind | null {
  const cell = detailCell.value;
  if (cell && cell.id === id) return cell.kind;
  return roundKinds.value.get(id) ?? null;
}

/**
 * **任意一个敌人**本回合会走的那几条路线（一条一行）。
 *
 * 详情卡与「上屏」共用这一份：卡上点开看的是它，游戏画面上的覆盖层画的也是它 —— 两处口径必须
 * 完全一样，所以不复制第二套判断。只有飞行敌人才有（内核 `needsRouteMap`）：地面敌人沿地形走到门，
 * 那张棋盘上写着门在哪，叠线只会把实机图糊住。路线号由内核按「机动·形态」取
 * （`routeIndicesOfSlot`）—— 真实敌人是随机替换槽位的，它可能落在任何一条同类槽位用到的路线上，
 * 所以「它的所有路线」就是这一批。
 */
function routesOfEnemy(id: string): DetailRoute[] {
  const level = roundLevel.value;
  if (!level) return [];
  if (isBossEnemy(id)) return bossRoutes(level);
  // 悬赏怪：挂到本关**第一条同机动的普通槽位**上（客户端 `_GetSpEnemyActionData`），
  // 所以同一回合的飞行悬赏只有一条线，与具体是哪只无关（ADR-0037 §6d）。
  if (isBountyEnemy(id)) {
    const host = bountyHostRoute(level, "FLY");
    return host === null ? [] : routeRows(level, [host], "悬赏 · 飞行", "bounty-own-");
  }
  const kind = detailKindOf(id);
  if (!kind) return [];
  const m = motionOf(id);
  if (!needsRouteMap(m) || !m) return [];
  const rows = routeRows(level, routeIndicesOfSlot(level, kind, m), slotMeaningOf(m, kind));
  // 悬赏怪不在随机组里（它由机变 / 策略追加），所以自己一行：`悬赏 · 飞行`。
  // 只在会出飞行悬赏的回合（3/4/11）加，颜色排在槽位路线后面，别和「这个敌人自己的线」撞色。
  //
  // 但它经常和本组某条路线**逐点相同**（回合 3/4/11 的宿主动作就是「飞行·普通」的第一条，
  // 而`飞行·普通`本来就在这个敌人的路线里）—— 再画一遍只会被后画的整条盖住、图例上还多一行
  // 颜色。所以先按几何找同一条：找到就把「悬赏同线（N）」并进那一行，找不到才单独加行。
  const bounty = bountyFlyRoute.value;
  if (bounty !== null) {
    const extra = routeRows(level, [bounty], "悬赏 · 飞行", "bounty-", rows.length);
    const sigOf = (row: DetailRoute) =>
      JSON.stringify(row.strokes.map((s) => s.points.map((p) => [p.col, p.row])));
    const want = extra.length ? sigOf(extra[0]) : "";
    const hit = want ? rows.find((row) => sigOf(row) === want) : undefined;
    if (hit) hit.sub = `${hit.sub} · 悬赏同线（${bounty}）`;
    else rows.push(...extra);
  }
  return rows;
}

/** 详情卡下方那几条路线：被点的那个敌人自己的（与「上屏」同一份 `routesOfEnemy`）。 */
const detailRoutes = computed<DetailRoute[]>(() => (detailId.value ? routesOfEnemy(detailId.value) : []));

/**
 * 路线区那行说明：这一块**会出现**的几种情况下为什么没有线（这类槽位本回合没排 / 首领没出场 /
 * 没有关卡数据）。非飞行敌人整块不渲染（见 `detailRouteVisible`），所以这里不再有「地面敌人」那一条。
 */
const detailRouteNote = computed(() => {
  if (!detailRouteVisible.value) return "";
  if (!roundLevel.value) return "这一回合没有关卡数据";
  if (detailIsBoss.value) {
    if (detailRoutes.value.length) return "";
    return isBossRound(run.value.round) ? "本回合没有这首领的出场路线" : "";
  }
  if (detailIsBounty.value) {
    return detailRoutes.value.length ? "" : "本关没有飞行槽位";
  }
  const id = detailId.value;
  const m = id ? motionOf(id) : null;
  const kind = id ? detailKindOf(id) : null;
  if (!id || !m || !kind) return "";
  if (!detailRoutes.value.length) {
    return `本回合没有「${slotMeaningOf(m, kind)}」槽位`;
  }
  return "";
});

/** 图例上那一小段：「9 段」/「原地不动」（一步都不走的路线画的是点，不是线） */
function routeLenText(rt: DetailRoute): string {
  if (rt.strokes.length) return `${rt.strokes.length} 段`;
  return rt.markers.length ? "原地不动" : "无路径";
}

/** 图例那行的悬停：只写这一下会做什么（显 / 隐 + 是哪一条） */
function routeToggleTitle(rt: DetailRoute): string {
  return `${isRouteHidden(rt.key) ? "显示" : "隐藏"}${rt.label}（${rt.sub}）`;
}
/** 手动藏起来的路线（键 = `DetailRoute.key`）：一条一行，点一下切显隐（用户 2026-11-21） */
const hiddenRoutes = ref<Set<string>>(new Set());
function isRouteHidden(key: string): boolean {
  return hiddenRoutes.value.has(key);
}
function toggleRoute(key: string) {
  const next = new Set(hiddenRoutes.value);
  if (!next.delete(key)) next.add(key);
  hiddenRoutes.value = next;
}
/** 换敌人 / 换回合 = 重新全部显示（藏线是「这一眼看不清」的临时动作，不该跟着跑到下一个敌人） */
watch([detailId, () => run.value.round], () => {
  hiddenRoutes.value = new Set();
});

/** 真正画出来的那些：藏起来的不画，但图例上仍留着那一行（不然就点不回来了） */
const visibleRoutes = computed(() => detailRoutes.value.filter((rt) => !hiddenRoutes.value.has(rt.key)));

// ---- 实机战场底图（`docs/adr/0037` §6c）----
//
// 底图来自 PRTS 战场一览（每张战场 3 个场地，910×512，`scripts/gen_autochess_stage_images.py`）；
// 客户端没有整张战场图，只有地块材质。网格 → 底图的对应关系靠**标定**（4 个角点，解单应矩阵）。
//
// ⚠️ **标定不在程序里做**（用户 2026-11-21：「将 hud 中的标定功能从程序中去掉，以后标定都直接在
// 本地网页做」）：HUD 只**读** `config.act3StageCalibrations[键]`（键 = `<地形id>-<场地号>`，同键
// 覆盖 `src/stageCalibrations.ts` 里那份从旧仓搬来的常量，ADR-0071），数据由本地标定页产出
// （`scripts/gen_calib_page.mjs` 生成页面，`scripts/import_stage_calibrations.mjs` 把导出的 JSON
// 写回配置）。没标过的场地就退回网格画法 —— 这里不再有拖角点的界面。

/** 界面上要画的那张实机底图（本局战场 + 本回合的场地）；没选战场 = null */
/**
 * 本局战场（`#01`~`#12` 那种两位编号）。三个来源，按可靠程度排：
 *   ① **抓包**（ADR-0059）：`300` 的 `stageId`（`act3autochess_m03`）—— 服务端下发的关卡 id，
 *      进局第一帧就有，不用扫堆；
 *   ② 内存（`Snapshot.battlefield`）：`LevelData.levelId` 里的 `_mNN`，要靠扫堆找字符串；
 *   ③ 记录板里存下的那份（`HudRun.battlefieldNo`；2026-11-28 之前由 OCR 写，现在只当遗留字段）。
 *
 * 为什么把 ① 提到最前：内存那份是「数堆里 `level_act3autochess_mNN` 出现次数、谁最多且在增长
 * 就是谁」，上一局的残留会污染它；抓包这份是明文，没有这个问题。
 */
const battlefieldNo = computed<string | null>(
  () =>
    battlefieldOfStageId(netScene.value?.stageId) ??
    live.value?.battlefield ??
    run.value.battlefieldNo,
);
/** 编号是不是抓包给的（图旁边标来源用） */
const battlefieldFromNet = computed(() => !!battlefieldOfStageId(netScene.value?.stageId));
const battlefieldFromMemory = computed(
  () => !battlefieldFromNet.value && !!live.value?.battlefield,
);

/**
 * 内存转储里那张「本局战场」底图（用户 2026-11-25：「实机里可没有显示 mxx 这个 id，我只能认图」）。
 *
 * 取**常规场地**（`fields.index === 1`，回合 1–13 那张）—— 游戏「确认本局信息」页右上角那块
 * 「本局地图」就是它，所以拿这一张去对屏幕最快。没读到战场就没有图，不拿别的战场顶替。
 */
const battlefieldImgUrl = computed<string | null>(() => {
  const f = battlefieldEntry.value?.fields.find((x) => x.index === 1);
  return f ? `/stage-act3/${f.file}` : null;
});
/** `HudRun` 里存下的那份编号（2026-11-28 前由 OCR 写；现在只用来标注「和抓包/内存不一致」） */
const battlefieldOcrNo = computed<string | null>(() => run.value.battlefieldNo);
const stageField = computed(() => stageFieldOfRound(stages.value, battlefieldNo.value, run.value.round));
/**
 * 本局战场清单条目：详情卡拿它的名字与场地用途（`battlefieldNo` 由抓包 / 内存给，
 * HUD 里不再手选 —— ADR-0037 §14）。
 */
const battlefieldEntry = computed(() => battlefieldOf(stages.value, battlefieldNo.value));

/**
 * 本局战场那一行（用户 2026-11-25：「1 补上」）。
 *
 * 来源见 `battlefieldNo`：抓包（`300.stageId`）→ 内存（`LevelData.levelId`）→ 记录板里的
 * 遗留字段。都没有就写「—」，不猜。
 */
const battlefieldLabel = computed(() => battlefieldEntry.value?.label ?? battlefieldNo.value ?? null);
const battlefieldTip = computed(() => {
  const entry = battlefieldEntry.value;
  const no = battlefieldNo.value;
  if (!no) return "本局战场还没读到";
  const source = battlefieldFromNet.value ? "抓包" : battlefieldFromMemory.value ? "内存" : "记录板";
  return entry
    ? `本局战场 ${entry.label}（地形 ${entry.terrainId}）· 来源：${source}`
    : `本局战场 #${no}（清单里没有这一张）· 来源：${source}`;
});
/** 底图尺寸（清单里写死的 910×512） */
const STAGE_W = computed(() => stages.value?.width ?? 910);
const STAGE_H = computed(() => stages.value?.height ?? 512);

/** 当前回合棋盘的**格子坐标**四角：左上 / 右上 / 右下 / 左下（格子索引，不是像素） */
const gridCorners = computed<Pt[]>(() => {
  const l = roundLevel.value;
  if (!l) return [];
  const maxC = l.mapCols - 1;
  const maxR = l.mapRows - 1;
  return [
    { x: 0, y: 0 },
    { x: maxC, y: 0 },
    { x: maxC, y: maxR },
    { x: 0, y: maxR },
  ];
});

/** 已保存的 4 个角点（像素）；没有就是 null */
function flatCorners(flat: unknown): Pt[] | null {
  if (!Array.isArray(flat) || flat.length !== 8) return null;
  const out: Pt[] = [];
  for (let i = 0; i < 4; i++) out.push({ x: Number(flat[i * 2]), y: Number(flat[i * 2 + 1]) });
  return out.every((p) => Number.isFinite(p.x) && Number.isFinite(p.y)) ? out : null;
}

/**
 * 这张场地的四角：**`config` 同键优先**（用户以后重标只改配置），其次代码里那份从旧仓搬来的
 * 手动标定（`src/stageCalibrations.ts`，10 组，ADR-0071）。都没有 = 没标过，退回网格画法。
 *
 * 「每张场地各标一次」不变：同机位不等于同一组四边形，30 张底图就是 30 组四角（ADR-0037 §6c）。
 */
function savedCorners(key: string | undefined): Pt[] | null {
  if (!key) return null;
  return (
    flatCorners(config.act3StageCalibrations?.[key]) ??
    flatCorners(ACT3_STAGE_CALIBRATIONS[key])
  );
}

/** 界面上画的那张实机底图（本回合那张）；没选战场 / 该场地画不出来 = null */
const shownField = computed(() => stageField.value);

/** 这张场地用户标的四角；没标过就没有（退回网格画法） */
const activeCorners = computed<Pt[] | null>(() => savedCorners(shownField.value?.key));

/** 网格 → 底图的单应矩阵（角点齐了才有） */
const stageCalib = computed<number[] | null>(() => {
  const c = activeCorners.value;
  const g = gridCorners.value;
  if (!c || g.length !== 4) return null;
  return solveHomography(g, c);
});

/** 标定过才画实机图；没标定就退回网格（一张没有路线的空底图没有意义） */
const stageReady = computed(() => !!shownField.value && !!stageCalib.value);

/**
 * 游戏画面上的「路线」按钮开不开（ADR-0194）。
 *
 * 屏幕投影已经改「相机解析投影」（ADR-0199）—— 它**不读**底图四角标定，只要这一回合有关卡数据
 * （路线号、棋盘大小）就画得出来。此前这里借用 `stageReady`（= 认得战场 **且** 标定过），
 * 于是一旦某张场地没有四角标定，卡片上连「路线」两个字都没有，看起来像功能没了。
 * 所以拆开：`stageReady` 只留给**详情卡里那张底图预览**，覆盖层看 `overlayReady`。
 */
const overlayReady = computed(() => !!roundLevel.value);

/** 格子坐标 → 实机像素（没标定就没得算） */
function stagePts(points: RoutePoint[]): string {
  const h = stageCalib.value;
  if (!h) return "";
  return points
    .map((p) => {
      const q = applyHomography(h, { x: p.col, y: p.row });
      return `${q.x.toFixed(1)},${q.y.toFixed(1)}`;
    })
    .join(" ");
}
/** 格子坐标 → 网格像素（未标定时的兜底画法） */
function gridPts(points: RoutePoint[]): string {
  return points.map((p) => `${p.col * CELL_SIZE + CELL_SIZE / 2},${p.row * CELL_SIZE + CELL_SIZE / 2}`).join(" ");
}
/** 出 / 守格在两种模式下的位置（单个格子中心） */
function cellPt(p: RoutePoint): Pt {
  const h = stageCalib.value;
  if (h) return applyHomography(h, { x: p.col, y: p.row });
  return { x: p.col * CELL_SIZE + CELL_SIZE / 2, y: p.row * CELL_SIZE + CELL_SIZE / 2 };
}

// ---- 游戏画面上的路线覆盖层（ADR-0071）----
//
// 用户 2026-12-03：「准备阶段，点击当回合的飞行怪卡片上的路线按钮，就直接在游戏画面上搞一个
// 透明的覆盖层，用标定的数据将路线直接显示在游戏画面上」。
//
// 分工：**这一窗只算「格子 → 底图像素」**（`stageCalib`，老标定），覆盖层窗（`hud-overlay`）
// 只知道一个**单应矩阵**（底图像素 → 归一化客户区）与算好的像素坐标 —— 它不读标定、不碰游戏。
// 于是「换机位 / 换分辨率」只动单应，「换战场」只动标定，两件事解耦。
//
// 为什么单应不是相似变换：准备阶段下方商店会让相机拉远 / 上移，与 PRTS 那张图不是同一机位
// （用户 2026-12-03 实测「线整体偏移」）；棋盘是一块平面，两个机位之间正好是一个单应。
//
// 覆盖层是**点击穿透**的：它盖在游戏上但不吃鼠标，玩家该点游戏还是点游戏。

/** 正上屏的那个敌人 id；null = 没上屏（再点一次同一只 = 收起） */
const overlayEnemy = ref<string | null>(null);


/**
 * 相机档位（点覆盖层时现问 Rust 要一次）。
 *
 * 为什么不放快照：快照只有内存扫描在跑时才更新，而单人局没有 `300`、扫描根本不开 ——
 * 字段写法在单人局永远拿不到值（ADR-0082 §3）。相机探针是独立线程，随时可问。
 */
const cameraPosType = ref<number | null>(null);

/** 相机位置（世界坐标）；`null` = 还没定位到相机（ADR-0086） */
const cameraPose = ref<[number, number, number] | null>(null);

/**
 * 上面两个读数有多旧（毫秒，ADR-0125）；`null` = 还没读到过。
 *
 * 探针丢地址时要全量扫堆（实测 16.5 s），这期间档位 / 位姿停在上一拍 —— 2026-12-08 04:12:30 /
 * 04:12:36 两张截图正好落在这么一段窗口里，JSON 里 `posType` 都是旧值 `1`。超过
 * `CAM_STALE_MS` 就不拿位姿认相位、也不往学习表里记。
 */
const cameraAge = ref<number | null>(null);
/** 读数超过这个年龄就当它「不可信」（探针 250 ms 一拍，留足余量） */
const CAM_STALE_MS = 3000;
/** 至少成功问过一次探针（决定机位行要不要显示「档位未读」，免得一开窗就喊） */
const cameraReadDone = ref(false);

/**
 * 覆盖层那三张机位单应的键：类型在 `hudDebug.ts`（转储那段也要用它，别两边各写一份）；
 * `null` = 当前这一档视角没有对应单应。
 */

/**
 * 相机档位 → 相位（ADR-0139）。
 *
 * `AutoChessCameraPlugin.m_positionType`（插件 `+0x3C`）的类型是 **`PositionType` 语义枚举**，
 * 档位就是枚举序数；名字里就写着是哪个视角。`0..3` 那个后缀只是「这张图这一局用的第几个镜头格」，
 * 换图 / 换边 / 换局会变 —— 按具体值写表必错，按**组**判定是稳的。
 *
 * | 序数 | `PositionType` | 视角 | 相位 |
 * |---|---|---|---|
 * | 1..4 | `PREPARE_NORMAL_HAND_0..3` | 准备·手牌 | 商店关 |
 * | 5..8 | `PREPARE_NORMAL_SHOP_0..3` | 准备·商店 | 商店开 |
 * | 9..12 | `PREPARE_NORMAL_ENEMY_0..3` | 准备·敌人枪线 | 无单应 |
 * | 13..16 | `PREPARE_BOSS_HAND_LEFT/RIGHT_0..1` | 首领准备·手牌 | 商店关 |
 * | 17..20 | `PREPARE_BOSS_SHOP_LEFT/RIGHT_0..1` | 首领准备·商店 | 商店开 |
 * | 21..22 | `PREPARE_BOSS_ENEMY_0..1` | 首领准备·敌人 | 无单应 |
 * | 23..26 | `BATTLE_SELF_0..3` | 自机作战 | 作战 |
 * | 27..29 | `BATTLE_HELP_LEFT/MID/RIGHT` | 助战视角 | 无单应 |
 * | 30..35 | `BATTLE_BOSS_LEFT/MID/RIGHT_0..1` | 首领战视角 | 无单应 |
 * | 36 | `CUSTOM_CHARACTER` | 自定义机位 | 无单应 |
 *
 * 序数与相机 z 一一对应（54,298 行 `[camera]` 实测）：1..4 / 13..16 都是 `z=-10.26`，
 * 5..8 / 17..20 都是 `-11.76`，23..26 是 `-9.26`。即这是**游戏自己报的视角**，不是从位姿反推。
 * 没有单应的那几档（敌人枪线 `-8.06`、助战 `-8.76`、拉远 `-11.76`）不画，见 `overlayPhase()`。
 */
const PHASE_BY_POS_TYPE: ReadonlyArray<{
  from: number;
  to: number;
  /** 只进日志 / 悬停的名字 */
  name: string;
  /** `null` = 这一档没有机位单 */
  phase: PhaseKey | null;
}> = [
  { from: 1, to: 4, name: "准备·手牌", phase: "prep_shop_closed" },
  { from: 5, to: 8, name: "准备·商店", phase: "prep_shop_open" },
  { from: 9, to: 12, name: "准备·敌人", phase: null },
  { from: 13, to: 16, name: "首领准备·手牌", phase: "prep_shop_closed" },
  { from: 17, to: 20, name: "首领准备·商店", phase: "prep_shop_open" },
  { from: 21, to: 22, name: "首领准备·敌人", phase: null },
  { from: 23, to: 26, name: "自机作战", phase: "battle" },
  { from: 27, to: 29, name: "助战视角", phase: null },
  { from: 30, to: 35, name: "首领战", phase: null },
  { from: 36, to: 36, name: "自定义机位", phase: null },
];

/** 档位 → 相位；`undefined` = 还没读到（空 / `0`=NONE / 越界），交给旧链兜底 */
function phaseFromPosType(pt: number | null): PhaseKey | null | undefined {
  if (pt == null || !Number.isInteger(pt) || pt <= 0) return undefined;
  for (const g of PHASE_BY_POS_TYPE) {
    if (pt >= g.from && pt <= g.to) return g.phase;
  }
  return undefined;
}

/** 档位的中文短名（只进日志，不进界面正文） */
function posTypeLabel(pt: number | null): string {
  if (pt == null) return "-";
  for (const g of PHASE_BY_POS_TYPE) {
    if (pt >= g.from && pt <= g.to) return `${g.name}(${pt})`;
  }
  return `未知档位(${pt})`;
}

/**
 * 相机读数（档位 / 位姿 / 年龄）多久取回来一次。
 *
 * 探针自己在 Rust 侧 250 ms 一拍地读，**这里只负责把值取回来**：不取的话转储页与机位行只在
 * 点按钮时才动（用户 2026-12-09 21:1x：「转储页的机位那段不是实时更新的吗」）。一次三个命令、
 * 读的全是缓存地址，1 s 一次可以忽略。
 */
const CAM_POLL_MS = 1000;

/** 正在取的那一次；轮询与点击撞上时共用同一次读，不排队也不丢（见 `refreshCameraState`） */
let camInflight: Promise<void> | null = null;

/**
 * 保证同一时刻只有一次相机读。
 *
 * 为什么不能简单「忙就跳过」：点「关 / 开 / 战」要在**这一拍**记位姿（`teachPhaseNow`），
 * 跳过会让它拿着上一拍的值去记 —— 相机已经换了相位时就是记错。所以撞上时等同一张 promise。
 */
async function refreshCameraState(): Promise<void> {
  if (camInflight) return camInflight;
  camInflight = readCameraState().finally(() => {
    camInflight = null;
  });
  return camInflight;
}

/** 上一次失败的原因：轮询会把同一句刷满日志，只在「换了一种错」时再写一行 */
let camLastError = "";
function camLogOnce(msg: string) {
  if (camLastError === msg) return;
  camLastError = msg;
  api.logMark(msg);
}

async function readCameraState(): Promise<void> {
  // **这一步失败绝不能拖死点击**。2026-12-04 23:08 就栽在这：Vite 服务的是旧 `api.ts`
  // （磁盘上已经有 `cameraPose`，服务端那份没有），调用 `api.cameraPose()` 抛 TypeError，
  // 异常被 `async` 吞掉 —— 「棋盘格」和「路线」点了完全没反应，连一行日志都没写。
  if (typeof api.cameraPositionType !== "function" || typeof api.cameraPose !== "function") {
    camLogOnce(
      "[phase] 前端 api 缺机位命令（Vite 可能在服务旧模块：重启 Vite 或 touch 一下 src/api.ts）",
    );
    return;
  }
  try {
    const [pt, pose, age] = await Promise.all([
      api.cameraPositionType(),
      api.cameraPose(),
      typeof api.cameraAge === "function" ? api.cameraAge() : Promise.resolve(null),
    ]);
    cameraPosType.value = pt;
    cameraPose.value =
      Array.isArray(pose) && pose.length === 3 && pose.every((n) => Number.isFinite(n))
        ? [pose[0], pose[1], pose[2]]
        : null;
    cameraAge.value = typeof age === "number" ? age : null;
    cameraReadDone.value = true;
    camLastError = "";
  } catch (e) {
    // 轮询一起来之后这条会重复（老后端没重编时每 1 s 一次），所以同样只在换错时写
    camLogOnce(`[phase] 读机位失败（覆盖层照常画）：${String(e)}`);
  }
}

/**
 * 当前该用哪张机位单应（ADR-0079 / ADR-0139）。返回 `null` = **这一档视角没有单应**，不画。
 *
 * ① 手动指定（ADR-0083）：用户点了「关 / 开 / 战」就按它，包括在没有单应的视角下硬画；
 * ② 相机档位（`PositionType` 枚举，ADR-0139）：读到就信它 —— 这是唯一能分清
 *    「商店关 / 商店开」（两档差 1.5 个世界单位、位姿还跨局平移）又不依赖学习的信号，
 *    并且能认出「敌人枪线 / 助战 / 首领战」这些**没有单应**的视角；
 * ③ 档位还没读到（空 / `0` / 越界）才退回：学过的位姿（ADR-0086，读数太旧就不认，ADR-0125）
 *    → 服务端 `state` 4~6 = 作战 → 兜底「商店开」。
 *
 * 为什么顺序是「档位优先，位姿退后」：2026-12-09 的日志里 28 次开覆盖层，按位姿查表有 12 次
 * 认不出（同一张图的位姿跨局整体平移，表里那条失配）而落到「一律商店开」；同一批数据的档位
 * 分组 100% 对得上相机 z。见 ADR-0139 §3。
 */
function overlayPhase(): PhaseKey | null {
  return phaseDecision().phase;
}

/** 相位 + 它是凭什么定下来的（转储里要写出来，ADR-0139 §5） */
function phaseDecision(): { phase: PhaseKey | null; from: PhaseSource } {
  const byType = phaseFromPosType(cameraPosType.value);
  if (byType !== undefined) return { phase: byType, from: "posType" };
  const st = live.value?.status?.state;
  if (typeof st === "number" && st >= 4 && st <= 6) return { phase: "battle", from: "state" };
  return { phase: "prep_shop_open", from: "fallback" };
}

/**
 * 解析投影失败时**同一句只写一次**（同一 `what` + 同一原因 + 同一档位）。
 *
 * 为什么需要它：准备阶段相机会在两组镜头格之间来回换（实测 2 次/秒），覆盖层跟着 `cameraPosType`
 * 重画；一次「算不出来」若每拍写一行，8 MB 的 `app.log` 几分钟就被刷掉。原因或档位一变就重写。
 */
const projLogSeen = new Map<string, number>();
const PROJ_LOG_AGAIN_MS = 60_000;
function projLogOnce(what: string, sig: string, msg: string) {
  const key = `${what}|${sig}`;
  const now = Date.now();
  const last = projLogSeen.get(key) ?? 0;
  if (now - last < PROJ_LOG_AGAIN_MS) return;
  projLogSeen.set(key, now);
  api.logMark(msg);
}

/**
 * 同一视角家族的四个镜头格锚点（ADR-0194）：`m_option` 表里 `posType` 落在同一组的那些条目。
 *
 * 组界来自 `PHASE_BY_POS_TYPE`（1..4 手牌 / 5..8 商店 / 23..26 作战 …），与相位判定同一套口径 ——
 * 免得「哪几个档位是一家人」在两处各写一份。
 */
function anchorsOf(posType: number, options: [number, number[]][] | null): [number, number, number][] {
  if (!options?.length) return [];
  const g = PHASE_BY_POS_TYPE.find((x) => posType >= x.from && posType <= x.to);
  if (!g) return [];
  const out: [number, number, number][] = [];
  for (const [k, v] of options) {
    if (k < g.from || k > g.to) continue;
    if (v.length < 3 || !v.slice(0, 3).every((n) => Number.isFinite(n))) continue;
    out.push([v[0], v[1], v[2]]);
  }
  return out;
}

/**
 * 这一拍的解析投影（ADR-0199 / ADR-0194）—— **算不出来就写一行日志再返回 `null`**。
 *
 * 为什么要专门包一层：2026-12-12 R7 用户点「路线」**完全没反应、`app.log` 里一个字都没有**，
 * 查下来是那一刻相机落在另一组镜头格上（`posType` 3/7/25），四角全在相机背后 →
 * `modelHomography` 返回 `null` → 调用方静默 `return`。ADR-0199 §3 本来就写着「任何一样拿不到就
 * 不画，并写一行 `[route] 解析投影缺 ...`」，这一层就是把那句话落实：**原因分开写**
 * —— 缺位姿 / 缺该档机位表 / 缺客户区，以及「一个场地根都不成立」。
 *
 * `what` 是日志前缀（`route` / `route-test`），两个入口共用这一套诊断。
 */
async function projectionNow(what: string): Promise<ProjectedBoard | null> {
  const cam = await api.cameraProjectionState().catch(() => null);
  const gap: string[] = [];
  if (!cam) gap.push("位姿（相机探针还没定位到相机）");
  else {
    if (!cam.option) gap.push(`m_option[posType=${cam.posType}]（该档机位表里没有这一档）`);
    if (!cam.client) gap.push("游戏客户区（没找到游戏窗口）");
  }
  if (gap.length) {
    projLogOnce(
      what,
      `gap:${gap.join(",")}:${cam?.posType ?? "-"}`,
      `[${what}] 解析投影缺：${gap.join(" / ")} posType=${cam?.posType ?? "-"} ` +
        `视角=${posTypeLabel(cam?.posType ?? null)} poseAge=${cameraAge.value ?? "-"}`,
    );
    return null;
  }
  const anchors = anchorsOf(cam!.posType, cam!.options);
  const board = modelHomographyDetailed({
    pos: cam!.pos,
    quat: cam!.quat,
    option: cam!.option!,
    client: cam!.client!,
    anchors,
  });
  if (!board) {
    projLogOnce(
      what,
      `arena:${cam!.posType}`,
      `[${what}] 解析投影一个场地根都不成立（四角在相机背后 / 屏幕外）：posType=${cam!.posType} ` +
        `视角=${posTypeLabel(cam!.posType)} client=${cam!.client!.map((n) => n.toFixed(0)).join("x")} ` +
        `锚点=${anchors.length} pose=${cam!.pos.map((n) => n.toFixed(2)).join(",")}`,
    );
  }
  return board;
}

/**
 * 把某个敌人的路线摊成**格坐标**（覆盖层按解析投影的「格→归一化」单应铺到游戏画面上）。
 *
 * 两条失败路径都要留话（ADR-0194）：这个敌人本回合没有可画的路线（槽位没排 / 悬赏宿主没找到），
 * 与「解析投影这一拍算不出来」是两回事，日志必须分得开。
 */
async function overlayPayloadFor(
  id: string,
): Promise<{ payload: RouteOverlayPayload; board: ProjectedBoard } | null> {
  const field = shownField.value;
  const rows = routesOfEnemy(id);
  if (!rows.length) {
    api.logMark(
      `[route] 这个敌人本回合没有可画的路线 id=${id} stage=${field?.key ?? "-"} ` +
        `形态=${detailKindOf(id) ?? "-"} 机动=${motionOf(id) ?? "?"} 悬赏=${isBountyEnemy(id)}`,
    );
    return null;
  }
  const board = await projectionNow("route");
  if (!board) return null;
  const toPx = (p: RoutePoint): [number, number] => [p.col, p.row];
  const strokes: RouteOverlayStroke[] = [];
  const markers: RouteOverlayMarker[] = [];
  for (const rt of rows) {
    for (const s of rt.strokes) {
      if (s.points.length >= 2) strokes.push({ color: rt.color, dashed: rt.motion === "FLY", points: s.points.map(toPx) });
    }
    for (const m of rt.markers) {
      const [x, y] = toPx(m);
      markers.push({ color: rt.color, x, y });
    }
  }
  if (!strokes.length && !markers.length) {
    api.logMark(`[route] 这个敌人的路线是空的（没有折线也没有落点）id=${id} 行数=${rows.length}`);
    return null;
  }
  return {
    board,
    payload: {
      // `stageKey` 只是日志里的标签（覆盖层只认单应 + 格坐标）。首领关（14/15）没有底图清单条目，
      // `shownField` 是 `null`，但路线照样画得出来 —— 别在这里又把它掐掉（ADR-0194）。
      stageKey: field?.key ?? stageLabel.value ?? "-",
      imageWidth: 9,
      imageHeight: 5,
      homography: board.homography,
      strokes,
      markers,
    },
  };
}

async function showRouteFor(id: string) {
  // 没有单应就不画（ADR-0139）：画错一档等于把线全推偏，比不画更误导
  if (!overlayPhase()) {
    dropRouteOverlay();
    api.logMark(
      `[route] 这一档视角没有机位单，不画：posType=${cameraPosType.value ?? "-"} ` +
        `视角=${posTypeLabel(cameraPosType.value)}`,
    );
    return;
  }
  const got = await overlayPayloadFor(id);
  if (!got) return;
  const { payload, board } = got;
  // 诊断：真实飞行路线也写一行（与棋盘格同一套字段），事后能对着日志查是哪一环出的问题
  api.logMark(
    `[route] id=${id} stage=${payload.stageKey} phase=${overlayPhase() ?? "none"} posType=${cameraPosType.value ?? "-"} ` +
      `视角=${posTypeLabel(cameraPosType.value)} 场地根=(${board.cand.dx},${board.cand.dy}) [${board.cand.from}] ` +
      `poseAge=${cameraAge.value ?? "-"} ` +
      `pose=${cameraPose.value ? cameraPose.value.map((n) => n.toFixed(2)).join(",") : "-"} ` +
      `strokes=${payload.strokes.length} markers=${payload.markers.length} ` +
      `角=${board.corners.map((c) => c.map((n) => n.toFixed(0)).join(",")).join(" | ")} ` +
      `H=[${payload.homography.map((n) => n.toExponential(4)).join(",")}]`,
  );
  try {
    await api.showRouteOverlay(payload);
    overlayEnemy.value = id;
  } catch (e) {
    // 覆盖层起不来（找不到游戏窗口等）不影响记录板本身，但必须留一行 —— 否则就是「点了没反应」
    api.logMark(`[route] 覆盖层起不来：${String(e)}`);
  }
}

async function toggleRouteOverlay(id: string) {
  if (overlayEnemy.value === id) {
    dropRouteOverlay();
    return;
  }
  await refreshCameraState();
  await showRouteFor(id);
}

/** 收起覆盖层（窗口留着，下次 show 不再重建）。 */
function dropRouteOverlay() {
  if (!overlayEnemy.value) return;
  overlayEnemy.value = null;
  void api.hideRouteOverlay().catch(() => {});
}

/**
 * 按**当前**相机档位重画已上屏的路线 / 棋盘格。
 *
 * 为什么需要（用户 2026-12-11）：解析投影的单应是从「点那一刻的 `posType`」算的；
 * 进作战、开关商店都会换档，相机位置跟着变 —— 不重画就会停在旧档上，整条线偏掉。
 */
async function redrawOverlay() {
  const cur = overlayEnemy.value;
  if (!cur) return;
  if (cur === TEST_ROUTE_ID) await showTestFor();
  else await showRouteFor(cur);
}

// 换回合 / 换战场 / 换场地 = 上一次画的那几条线已经不成立，覆盖层跟着撤掉
// ---- 测试路线（用户 2026-12-04：飞行怪不是每局都有，得有个随时能验证覆盖层的入口）----
//
// 画两条不依赖内存的合成路线：一条**飞行**（虚线，对角穿场），一条**地面**（实线，另一条对角）。
// 用途只是「看覆盖层有没有对上棋盘」，所以固定按 9×5 铺，且不写任何记录。

/** 测试路线在 `overlayEnemy` 里的占位 id（不会与真实敌人 id 冲突） */
const TEST_ROUTE_ID = "__test__";

const routeTestTip = "在游戏画面上画一遍 9×5 棋盘格（+ 一条虚线），用来核对覆盖层贴合度";
/** 截图的悬停说明：把「这一帧 + 当时的场地 / 相位 / 相机位姿」一起存下来，离线定常量用 */
const shotTip =
  "截一张游戏画面（Ctrl+Alt+S 也行），PNG 与同名 JSON 落到 shots/：JSON 记着场地 / 相位 / 相机位姿，用来存档与取证";

/**
 * **截图**（ADR-0124）：抓一张游戏画面，连同「当时是什么状态」一起落盘。
 *
 * 为什么要它：机位几何原来是靠四点标定在现场点棋盘角算的（ADR-0120），实机里不稳 ——
 * 改成用户手动截几张图，常量离线反解、可复核可重来。JSON 里必须带上**场地 / 相位 / 相机位姿**
 * 与**这张场地的四角**（底图像素），否则事后没法把截图和底图对上。
 *
 * 抓之前先把路线覆盖层收起来（`PrintWindow` 抓不到它，但退回屏幕 BitBlt 时会被拍进去）。
 */
async function takeShot() {
  api.logMark("[shot] 收到截图请求");
  try {
    await refreshCameraState();
    const field = shownField.value;
    const meta = {
      stageKey: field?.key ?? null,
      battlefield: run.value?.battlefieldNo ?? null,
      // `none` = 这一档视角没有机位单（ADR-0139）；与「没读到档位」的 `null` 区分开
      phase: overlayPhase() ?? "none",
      posType: cameraPosType.value,
      posTypeName: posTypeLabel(cameraPosType.value),
      pose: cameraPose.value,
      poseAgeMs: cameraAge.value,
      round: run.value?.round ?? null,
      state: live.value?.status?.state ?? null,
      modeId: live.value?.scene?.modeId ?? null,
      bossId: live.value?.scene?.bossId ?? null,
      viewport: { w: window.innerWidth, h: window.innerHeight },
      dpr: window.devicePixelRatio,
    };
    // 先把画着的线收掉：退回屏幕抓图时它会出现在照片里
    dropRouteOverlay();
    await new Promise((r) => window.setTimeout(r, 120));
    const path = await api.overlayShot(meta);
    api.logMark(`[shot] 已保存 ${path}`);
    shotDone.value = true;
    window.setTimeout(() => (shotDone.value = false), 1500);
  } catch (e) {
    api.logMark(`[shot] 失败：${String(e)}`);
  }
}

/** 截图成功后在按钮上闪一下「已存」 */
const shotDone = ref(false);
const shotLabel = computed(() => (shotDone.value ? "已存" : "截图"));

/** 合成路线：9×5 格线（画在半格处）+ 一条飞行对角线，用于肉眼核对覆盖层与棋盘的贴合。 */
function boardGridStrokes(): RouteOverlayStroke[] {
  const W = 9;
  const H = 5;
  const strokes: RouteOverlayStroke[] = [];
  for (let c = 0; c <= W; c++) {
    strokes.push({
      color: "#ffd400",
      dashed: false,
      points: [[c - 0.5, -0.5], [c - 0.5, H - 0.5]],
    });
  }
  for (let r = 0; r <= H; r++) {
    strokes.push({
      color: "#ffd400",
      dashed: false,
      points: [[-0.5, r - 0.5], [W - 0.5, r - 0.5]],
    });
  }
  const fly: [number, number][] = [];
  for (let i = 0; i < W; i++) fly.push([i, ((H - 1) * i) / (W - 1)]);
  strokes.push({ color: "#4dd2ff", dashed: true, points: fly });
  return strokes;
}

/** 合成路线的载荷（ADR-0199：格坐标 + 解析投影的「格→归一化」单应）。 */
async function testOverlayPayload(): Promise<{ payload: RouteOverlayPayload; board: ProjectedBoard } | null> {
  const board = await projectionNow("route-test");
  if (!board) return null;
  return {
    board,
    payload: {
      // 与 `overlayPayloadFor` 同口径：首领关没有底图清单条目（`shownField` 为 `null`），标签退到关卡短名
      stageKey: shownField.value?.key ?? stageLabel.value ?? "-",
      imageWidth: 9,
      imageHeight: 5,
      homography: board.homography,
      strokes: boardGridStrokes(),
      markers: [
        { color: "#ffd400", x: 0, y: 0 },
        { color: "#4dd2ff", x: 8, y: 4 },
      ],
    },
  };
}
async function showTestFor() {
  // 没有单应就不画（ADR-0139）：棋盘格推偏了看不出来对错，只会误导标定
  if (!overlayPhase()) {
    dropRouteOverlay();
    api.logMark(
      `[route-test] 这一档视角没有机位单，不画：posType=${cameraPosType.value ?? "-"} ` +
        `视角=${posTypeLabel(cameraPosType.value)}`,
    );
    return;
  }
  const got = await testOverlayPayload();
  if (!got) return;
  const { payload, board } = got;
  // 诊断：把实际用的参数写进 app.log，便于和离线算的结果逐项对（ADR-0080）
  api.logMark(
    `[route-test] stage=${payload.stageKey} phase=${overlayPhase() ?? "none"} posType=${cameraPosType.value ?? "-"} ` +
      `视角=${posTypeLabel(cameraPosType.value)} 场地根=(${board.cand.dx},${board.cand.dy}) [${board.cand.from}] poseAge=${cameraAge.value ?? "-"} ` +
      `pose=${cameraPose.value ? cameraPose.value.map((n) => n.toFixed(2)).join(",") : "-"} ` +
      `img=${payload.imageWidth}x${payload.imageHeight} ` +
      `角=${board.corners.map((c) => c.map((n) => n.toFixed(0)).join(",")).join(" | ")} ` +
      `H=[${payload.homography.map((n) => n.toExponential(4)).join(",")}]`,
  );
  try {
    await api.showRouteOverlay(payload);
    overlayEnemy.value = TEST_ROUTE_ID;
  } catch (e) {
    // 覆盖层起不来（找不到游戏窗口等）不影响记录板本身，但必须留一行 —— 否则就是「点了没反应」
    api.logMark(`[route-test] 覆盖层起不来：${String(e)}`);
  }
}
watch([() => run.value.round, () => shownField.value?.key], dropRouteOverlay);
// 相机档位变了（进作战 / 开关商店 / 换视角）→ 覆盖层重画；不重画就停在旧档上偏掉
watch(cameraPosType, () => void redrawOverlay());
onUnmounted(dropRouteOverlay);

async function toggleTestRoute() {
  if (overlayEnemy.value === TEST_ROUTE_ID) {
    dropRouteOverlay();
    return;
  }
  await refreshCameraState();
  await showTestFor();
}


/**
 * 详情卡是从哪儿点开的。
 *
 * 为什么记这个（用户 2026-11-24：「图鉴里不需要飞行路线」）：同一张详情卡有四个入口 ——
 * 游戏状态的**出怪卡片**（要路线，用户 2026-11-24 明确「飞行敌人还要有路线图」）、
 * **悬赏候选**卡（要路线，ADR-0037 §6d）、游戏状态那两枚**首领卡**（首领单独一条路）、
 * 以及**敌人图鉴的平铺格**（不要路线）。「图鉴」是查资料的地方；路线是「这一回合它从哪进来」
 * 的战场信息，摆在图鉴的详情里只会把卡撑长。
 */
const detailFrom = ref<"card" | "dex">("card");

/** 点小图标 / 卡片 → 看详情（`from` 决定这张卡里画不画路线、级别页签末尾有没有「回合 N」） */
function openDetail(enemyId: string, from: "card" | "dex" = "card") {
  detailFrom.value = from;
  detailId.value = enemyId;
}

/** 本局首领的图鉴敌人 id：首领卡上那枚头像 / 详情卡都用它（没读到 / 数据没加载完 → null） */
const runBossEnemyId = computed<string | null>(() =>
  run.value.bossId ? acEnemies.value?.bossEnemyMap?.[run.value.bossId]?.enemyId ?? null : null,
);

/** 点 Boss 那枚 → 看本局首领的详情（没选首领就什么也不做） */
function openBoss() {
  if (runBossEnemyId.value) openDetail(runBossEnemyId.value);
}

/**
 * 本局**隐藏首领**（回合 15 那枚「隐秘核心」）：只认内存里的 `SceneGameData.hiddenBossId`
 * （ADR-0045，准备阶段就有）。
 *
 * 为什么不去按 `run.bossId` 的「普通版 + 7」推：普通版和隐藏版**不是一一对应** —— 2026-11-24
 * 实机那一局是 `boss_4`（盐风主教昆图斯）配 `boss_14`（假想敌：械，隐秘核心），根本不是同一只，
 * 推出来必然是错的。没读到就写「？？？」。
 */
const hiddenBossId = computed<string | null>(
  () => netScene.value?.hiddenBossId || live.value?.scene?.hiddenBossId || null,
);

/** 本局隐藏首领的图鉴敌人 id（同上） */
const hiddenBossEnemyId = computed<string | null>(() =>
  hiddenBossId.value ? acEnemies.value?.bossEnemyMap?.[hiddenBossId.value]?.enemyId ?? null : null,
);

/** 点隐藏首领那枚 → 看它的详情（没读到就什么也不做） */
function openHiddenBoss() {
  if (hiddenBossEnemyId.value) openDetail(hiddenBossEnemyId.value);
}

/**
 * 隐藏首领**什么时候才露出来**（用户 2026-12-06：「不要直接显示，要到第 15 回合开始时才显示」）。
 *
 * 这一局的隐藏首领在准备阶段（`SceneGameData.hiddenBossId`）就已经读得到，提前摆一枚「？？？」
 * 等于先剧透「这局有隐藏首领」。所以看板上的那枚卡、图鉴里的「本局」标记都压到 R15 起。
 */
const hiddenBossRevealed = computed(() => run.value.round >= 15);

/**
 * 落盘：**补丁命令**，只写 `config.hudRun` 这一个字段。
 *
 * 为什么不用 `saveConfig()`（整份配置）：面板与 HUD 是同一个进程里的两个窗口，各自持有一份
 * 内存里的配置副本；面板那份是它启动时读的，它一保存就会把这里刚记的一整局抹掉。
 * 内存里也写一份，是为了同一窗口内的读（`config.hudRun`）仍然是最新的。
 */
/**
 * 这份 `HudRun` 里有没有**本局身份**（首领 / 禁约 / 战场 / 3 类）。
 *
 * 只有「读到了本局身份」的窗口才有资格把它落盘：空本落盘会经 Rust 广播到另一个窗口，
 * 把那边刚填好的首领 / 禁约清掉（ADR-0178 的实机回环）。
 */
function runHasIdentity(): boolean {
  const r = run.value;
  return (
    r.bossId !== null || r.battlefieldNo !== null || r.enemyTypes.length > 0 || r.bannedBonds.length > 0
  );
}

function persist(why = "") {
  if (why.startsWith("清场")) {
    void api.logMark(`[run] ${GROUP} 落盘(${why}) boss=${run.value.bossId ?? "-"}`);
  }
  config.hudRun = JSON.parse(JSON.stringify(run.value)) as HudRun;
  void api.saveHudRun(config.hudRun).catch(() => {
    /* 浏览器预览里也能写（落到 localStorage），真失败就算了：不影响这一局继续点 */
  });
}

/**
 * 实机回合变化 → 记录板跟过去（ADR-0043）。
 *
 * 只跟「变化」，不跟「每一次推送」：这张表是用户用来挑回合看成员的，把人从另一个回合
 * 拽回来会比「不自动跟」更烦。第一次拿到状态也会跟一次（HUD 在局中间打开时停在当前回合）。
 */
watch(liveRound, (r) => {
  if (r == null || r === run.value.round) return;
  // **空本不许落盘**（ADR-0178 / 2026-12-12 实机）：刚换窗口 / 刚清场那一刻 `run` 还是空的，
  // 这时把 `{...空本, round}` 写进 Rust 会广播出去，把**另一个窗口**刚填好的首领 / 禁约一起清掉；
  // 那个窗口下一拍再补回来、又被这里清掉 —— 两个窗口互相清，首领和盟约就一直是空的。
  if (!runHasIdentity()) {
    run.value = { ...run.value, round: r };
    return;
  }
  run.value = { ...run.value, round: r };
  persist("跟回合");
});

/**
 * 悬赏档收尾 → **清空这一档的状态**（用户 2026-11-29）。
 *
 * 判据 = `bountyStateOpen`：内存说的当前回合已经越过了这一档的最后一场
 * （R3 选的那档打 R3 / R4，R9、R11 各打本回合）。
 *
 * 只「藏起来」不够：`bountyKeys` 会留在配置里，下次打开 HUD / 重连时又被读出来；而这一档已经结束，
 * 那 6 张卡既选不了、怪也不会再来了。读不到当前回合（`bountyRoundNow = 0`）时
 * `bountyStateOpen` 恒为 true —— 看不见回合就不动数据。
 */
watch(
  bountyStateOpen,
  (open) => {
    if (open || !run.value.bountyKeys.length) return;
    // 同上：空本不落盘，别拿一次「清悬赏档」把另一个窗口的本局身份抹了
    if (!runHasIdentity()) {
      run.value = { ...run.value, bountyKeys: [] };
      return;
    }
    run.value = { ...run.value, bountyKeys: [] };
    persist("悬赏档收尾");
  },
  // HUD 在 R5 之后才打开时，开局那一刻就已经「过了」—— 不等下一次变化，直接清一次
  { immediate: true },
);

/**
 * 识别结果并进记录板（ADR-0042）。两件事：
 *
 * ① **换了一局**（排期指纹变了）→ 清掉上一局留下的悬赏候选。指纹存进 `HudRun.battleSig`：
 *    重启 App 再打开 HUD 仍是同一局，不会误清。
 *    （2026-11-24 / ADR-0046：手记下线后这里不再清 `roundMarks` —— 那个字段已经不存在了。）
 * ② 识别出来的「本局抽中的 3 类」直接写进记录板 —— 3 类是**一局的不变量**，它同时决定
 *    「游戏状态」的计数行画哪几类；OCR 识别（ADR-0038）也是这么直接填的。
 *    只在**正好凑齐 3 类**时写，集合一致时不重写。
 *
 * 两条都只在拿到**完整**排期时动手（指纹要求 15 个回合全认出来，3 类要求正好 3 个）——
 * 刚进局、表还没建全的那几拍不允许动用户的数据。
 */
watch([live, acEnemies, netScene], () => {
  const l = live.value;
  const nt = netScene.value;
  if (!l && !nt) return;
  let next = run.value;
  let dirty = false;

  const sig = l ? battleSignatureOf(acEnemies.value, l) : null;
  if (sig && sig !== (next.battleSig ?? "")) {
    next = { ...next, battleSig: sig, bountyKeys: [] };
    dirty = true;
  }

  // 换局（抓包种子变了）：上一局的悬赏候选必须清掉。
  // 只靠内存的 `battleSig` 不够 —— 没提权读不了内存时那一份是空的（ADR-0059 的三级来源）。
  const seed = nt?.stageSeed ?? 0;
  if (seed && seed !== netSeed.value) {
    netSeed.value = seed;
    if (next.bountyKeys.length) {
      next = { ...next, bountyKeys: [] };
      dirty = true;
    }
  }

  // **悬赏候选：只从抓包来**（`302.specialPreparation`，ADR-0061）。
  // 用户 2026-11-28 定稿：不用 OCR 兜底 —— `unitId` 就是载荷键，查表得到标题 / 描述 / 敌人 / 金币。
  // 只留 `autochess_bounties.json` 认得的键：R11 可能给装备 / 策略奖励（`allybuff_select_*`），不是悬赏卡。
  //
  // **选择回合过了就不再回填**（用户 2026-11-29）：`bounty.json` 是「本局最后一次 302」，R5 之后
  // 它还是 R3 那一档的 6 张；每拍照着它回填，会和「收尾清空」互相刷。R9 / R11 新一档 302 到达时
  // `bountyOfferOpen` 自然又变成 true，下一拍就会填上新的一档。
  const offer = bountyOfferOpen.value ? (netBounty.value?.slots ?? []) : [];
  if (offer.length) {
    // 数据还没加载完（`bounties` = null）时**不筛**，否则会拿一份空名单把上次的候选清掉
    const entries = bounties.value?.entries;
    const keys = entries
      ? offer.map((s) => s.unitId).filter((k) => entries.some((e) => e.key === k))
      : offer.map((s) => s.unitId);
    const cur = next.bountyKeys;
    if (keys.length !== cur.length || !keys.every((k, i) => k === cur[i])) {
      // `keys` 允许为空：R11 的 6 张全是增益时，上一档（R9）的悬赏卡必须清掉
      next = { ...next, bountyKeys: keys };
      dirty = true;
    }
  }

  // 本局 3 类特训：**抓包优先**（`300.enemyTypes`，服务端直给 3 类），抓不到才退回
  // 「从 15 个回合凑齐 3 类」那条（ADR-0059）。后者在开局前几回合凑不齐，HUD 上就没有这 3 类。
  const picked =
    nt && nt.enemyTypes.length === PICKED_ENEMY_TYPES
      ? nt.enemyTypes
      : l
        ? pickedTypesOf(acEnemies.value, l)
        : [];
  if (picked.length === PICKED_ENEMY_TYPES) {
    const cur = next.enemyTypes;
    if (cur.length !== picked.length || !picked.every((t) => cur.includes(t))) {
      next = { ...next, enemyTypes: picked };
      dirty = true;
    }
  }

  // 本局**首领 / 隐藏首领**：抓包（`300.bossId`）优先，其次内存（`SceneGameData`，准备阶段就有）。
  // 用户 2026-11-24 实测：「Boss 没有显示，只显示了隐藏首领」—— 隐藏首领一直读内存，
  // 首领却只认「识别」（OCR）；现在两路都不靠 OCR 了。
  const memBoss = l?.scene?.bossId ?? null;
  const boss = nt?.bossId || memBoss;
  if (boss && boss !== next.bossId) {
    next = { ...next, bossId: boss };
    dirty = true;
  }

  // 本局**禁用的盟约**：抓包（`300.bannedBonds`）优先 —— 服务端直接给这 10 条，
  // 比内存那份（`SceneGameData`）和 OCR 的圆盘颜色都硬（ADR-0059）。
  const bans = nt?.bannedBonds?.length ? nt.bannedBonds : (l?.scene?.bannedBonds ?? []);
  if (bans.length) {
    const cur = next.bannedBonds;
    if (cur.length !== bans.length || !bans.every((b) => cur.includes(b))) {
      next = { ...next, bannedBonds: [...bans] };
      dirty = true;
    }
  }

  // 本局**战场编号**（`#01`~`#12`）：抓包（`300.stageId` 的 `_mNN`）优先，其次内存。
  //
  // 2026-11-28 实机：这一格只在 `battlefieldNo` 那个 computed 里算过（显示用），**从没写进
  // `HudRun`** —— 结果落盘的 `hudRun.battlefieldNo` 是 `null`（那一局 `300` 明明给了 `m09`）。
  // 显示看着对，是因为 computed 每拍从 `net.scene` 现算；但 `scene.json` 一删（对局结束）、
  // 或者重开 HUD，战场就没了。和首领 / 禁用盟约 / 3 类同一口径：**读到了就写进记录板**。
  const bf = battlefieldOfStageId(nt?.stageId) ?? l?.battlefield ?? null;
  if (bf && bf !== next.battlefieldNo) {
    next = { ...next, battlefieldNo: bf };
    dirty = true;
  }

  if (dirty) {
    run.value = next;
    persist("识别/抓包");
  }
});

// ---- 盟约：看板分「可用 / 禁用」两半（ADR-0168）。禁用集由抓包 / 内存给，HUD 里没有手点 ----
/**
 * 本局**禁用集**：记录板抄的那份（`HudRun.bannedBonds`）优先，其次抓包 `300`，再退内存。
 *
 * 三路同一份 —— 以前「禁用集读到了吗」认这三路、筛「可用」时却只认 `run` 那份，
 * 准备阶段短暂会看到「可用 23」把禁用的也算进去（两处口径分叉）。现在筛选与就绪共用这一份。
 */
const liveBans = computed<string[]>(() => {
  if (run.value.bannedBonds.length) return run.value.bannedBonds;
  if (netScene.value?.bannedBonds?.length) return netScene.value.bannedBonds;
  return live.value?.scene?.bannedBonds ?? [];
});
/** 禁用集读到了吗：三路任意一份非空才算「知道这局禁了什么」 */
const bondsReady = computed(() => liveBans.value.length > 0);
/** 可用 / 禁用两半（用户 2026-12-11 的切换）：两半互补，分组与组内顺序同一口径（`hudModel`） */
const bondGroups = computed(() => usableBonds(bonds.value, liveBans.value));
const bannedGroups = computed(() => bannedBonds(bonds.value, liveBans.value));
/**
 * 盟约卡现在看哪一半：`usable` = 本局可用的（缺省），`banned` = 本局禁用的。
 * 只在内存里 —— 这是看板上的临时视角，不是版式设置（进 `config` 的是 ADR-0143 那几项）。
 */
const bondShow = ref<"usable" | "banned">("usable");
/** 这一半要铺的组（模板只画一份） */
const bondRows = computed(() => (bondShow.value === "usable" ? bondGroups.value : bannedGroups.value));
/** 两半各自的条数（块头两档上的数字） */
const usableCount = computed(() => bondGroups.value.reduce((n, g) => n + g.items.length, 0));
const bannedCount = computed(() => bannedGroups.value.reduce((n, g) => n + g.items.length, 0));

// ---- 盟约图标的悬停（ADR-0167）----
//
// 用户 2026-12-11：「盟约图标悬停显示其具体效果，要带具体数值的版本。信息窗和实况窗的都这么改。」
// 数据表里同一条效果有两条文本：`desc` 是「一定比例」的占位版，`effectDesc` 才有数值 —— 一律取后者
// （清洗与「受层数影响」的改写都在 `bondEffectText`）。三处画盟约图标的地方共用这一份，不各写一套：
//   ① 实况窗「盟约」块（可用 / 禁用两档，ADR-0168）；② 信息窗历史详情头的盟约盘（两半都列）；
//   ③ 信息窗对局记录回合表里的盟约格（图标 + 层数）。
//
// 层数那句**不写死具体层数**（用户同一天：「不要引入具体层数，而是把『受层数影响』替换成
// 具体怎么受层数影响」）—— 同一条盟约在不同玩家 / 不同回合层数不同，写一个层数就是假数；
// 所以正文里那句被换成「（每层 +0.9%）」这类增量，谁看都是自己那一层能对上的说法。
/** 盟约 id → 表中那一条（悬停按 id 查 `effectDesc`） */
const bondById = computed(() => new Map(bonds.value.map((b) => [b.bondId, b])));
/** 这条盟约带数值的效果正文；表里查不到（新赛季 / 表没加载到）就返回空串，不编。 */
function bondEffectOf(id: string): string {
  const b = bondById.value.get(id);
  return b ? bondEffectText(b) : "";
}
/**
 * 盟约池那类悬停（实况窗盟约块 / 历史详情盟约盘）：名字 ·（状态），再换行接效果正文。
 * 状态两处都要：历史详情写「可用 / 本局禁用」；实况窗切到禁用档时写「本局禁用」，可用档不带。
 */
function bondTipOf(id: string, name: string, state?: "banned" | "usable"): string {
  const bits = [name];
  if (state === "banned") bits.push("本局禁用");
  else if (state === "usable") bits.push("可用");
  const head = bits.join(" · ");
  const eff = bondEffectOf(id);
  return eff ? `${head}\n${eff}` : head;
}
/**
 * 回合表里一条盟约的悬停：层数 / 在场人数（谁撑起来的）/ 是否激活，再补效果正文。
 * 表格那一格只有图标 + 层数，效果写在这里才不用去别处查。
 */
function recBondTip(b: RecBondView): string {
  const head = `${b.name}：${
    b.layer === null ? "层数没读到" : `${b.layer} 层${b.layerTmp ? `（本场 +${b.layerTmp}）` : ""}`
  } · 在场 ${b.stack} 人${b.members.length ? `（${b.members.join('、')}）` : ""} · ${
    b.active ? "已激活" : "人数未达标，未激活"
  }`;
  const eff = bondEffectOf(b.id);
  return eff ? `${head}\n${eff}` : head;
}

/**
 * 首领的显示名：**隐藏首领要带「（隐秘核心）」**（用户 2026-11-21：「普通boss和隐藏boss区分一下」）。
 * 数据里两套同名（「假想敌：胄」），只在 id 上分普通 / `_2` —— 名字不加后缀，说「本局是哪个首领」
 * 这句话就等于没说（换的却是整张图）。
 */
function bossLabel(bossId: string | null): string {
  if (!bossId) return "";
  return bossName(bossId) + (isHiddenBoss(acEnemies.value, bossId) ? `（${HIDDEN_BOSS_LABEL}）` : "");
}

/** 本局首领是不是隐藏（隐秘核心）那一套 */
const runBossHidden = computed(() => isHiddenBoss(acEnemies.value, run.value.bossId));

/**
 * OBS 直播页控制通道（ADR-0228）：只暴露六张实况卡片的折叠状态，给独立的直播中控台用。
 * 只改本页的 `liveShut` 视图状态，不写配置、不落盘；`shut()` 的默认值仍按原口径。
 */
function lcGetLiveFolds(): Record<string, boolean> {
  const folds: Record<string, boolean> = {};
  for (const c of LIVE_CARDS) folds[c.id] = shut(c.id);
  return folds;
}

function lcSetLiveFold(id: string, folded: boolean): boolean {
  if (!LIVE_CARDS.some((c) => c.id === id)) return false;
  const want = folded === true;
  if (shut(id as LiveCardId) !== want) {
    liveShut.value = { ...liveShut.value, [id]: want };
  }
  return true;
}

defineExpose({ lcGetLiveFolds, lcSetLiveFold });
</script>

<template>
  <!-- 两个记录板家族窗口共用这一个根（ADR-0091）：`live` = 实况窗（固定 360 宽、高度跟内容、
       背景透明），`info` = 信息窗（普通可缩放、内容滚动）。 -->
  <div
    ref="rootEl"
    class="hud"
    :class="{ live: IS_LIVE, info: !IS_LIVE }"
    :style="liveLookStyle"
    v-bind="liveLookAttrs"
  >
    <!-- 实况窗**没有标题栏**（用户 2026-12-06 两轮：先「标题栏不要了」，再「直接用第一张卡的
         标题栏代替」）。无边框窗口总得有个东西能拖，于是**首卡块头兼任拖动柄**（见下面
         `.st-bh.is-drag`），顶上那条 8px 透明带已删。 -->


    <!-- 信息窗的应用栏（ADR-0092）：标题 + 状态 + 自检 + 两窗开关 + 退出。整条也是**拖动柄**：
         拖动交给 Rust 的 `hud_drag`（`SetWindowPos` + `SWP_NOACTIVATE`），不走原生拖动 ——
         游戏全屏时我们的窗口点得到但激活不了，原生拖动会原地不动（ADR-0100）。 -->
    <header v-if="!IS_LIVE" class="ia-bar" @pointerdown="dragInfo" @pointerup="endDrag" @pointercancel="endDrag" @lostpointercapture="endDrag">
      <span class="ia-brand">卫戍 HUD</span>
      <span class="ia-stat" :class="`is-${liveStatus.cls}`" :title="liveStatus.hint || undefined">
        <i />{{ liveStatus.text }}
      </span>
      <span class="grow" />
      <HudSelfCheck :season="live?.season ?? null" />
      <!-- 两窗各自的开关（ADR-0099）：`hud` = 实况窗的意图（游戏不在前台时会自己藏起来）；
           「最小化」= 把信息窗藏进托盘。回来一律走托盘左键 / Ctrl+Alt+H。 -->
      <button
        class="ia-tbtn"
        :class="{ on: liveWanted, wait: liveWaiting }"
        :title="hudBtnTitle"
        @click="toggleLiveWanted"
      >
        hud
      </button>
      <!-- 三枚窗口控制（用户 2026-12-09）：**设置 → 最小化 → 退出**，按 Windows 标题栏那样
           **合成一组**贴在应用栏右上角 —— 满高、无间距、无边框无圆角，悬停才出底色，
           关（退出）那一枚悬停是红底。可见的只有图标，文字只留在悬停里（ADR-0063 管的是**看得见的**文案）。 -->
      <span class="ia-winbtns">
        <button
          class="ia-winbtn"
          :class="{ on: settingsOpen }"
          title="设置"
          @click="openSettings"
        >
          <svg viewBox="0 0 24 24" aria-hidden="true">
            <circle cx="12" cy="12" r="3" />
            <path
              d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 0 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 0 1-2.83-2.83l.06-.06A1.65 1.65 0 0 0 4.6 15a1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 0 1 2.83-2.83l.06.06A1.65 1.65 0 0 0 9 4.6a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 0 1 2.83 2.83l-.06.06A1.65 1.65 0 0 0 19.4 9v.09a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z"
            />
          </svg>
        </button>
        <button
          class="ia-winbtn"
          title="最小化到托盘（点托盘图标或 Ctrl+Alt+H 回来）"
          @click="hideToTray"
        >
          <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M5 15h14" /></svg>
        </button>
        <!-- 退出 = app.exit（穿透那套已随 ADR-0094 删除） -->
        <button class="ia-winbtn danger" title="退出 HUD" @click="closeHud">
          <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M6.4 6.4l11.2 11.2M17.6 6.4L6.4 17.6" /></svg>
        </button>
      </span>
    </header>

    <!-- Tab 栏：一个窗口里分页（ADR-0092）。实况窗没有它。 -->
    <nav v-if="!IS_LIVE" class="ia-tabs">
      <button
        v-for="t in infoTabs"
        :key="t.id"
        class="ia-tab"
        :class="{ on: infoTab === t.id }"
        @click="infoTab = t.id"
      >
        {{ t.label }}
      </button>
    </nav>

    <!-- 工具栏：每页一行，左边是这一页的标题与计数，右边是筛选 / 视图切换 -->
    <div v-if="!IS_LIVE" class="ia-tools">
      <template v-if="infoTab === 'enemies'">
        <span class="ia-h1">{{ infoEnemyTiles.length }} 种敌人</span>
        <span class="ia-sub">{{ dexTypes.length }} 类 · 首领 {{ bossDexGroups.reduce((n, g) => n + g.list.length, 0) }}</span>
        <span class="grow" />
        <span class="ia-view">
          <button :class="{ on: infoView === 'grid' }" title="网格" @click="infoView = 'grid'">
            <svg viewBox="0 0 16 16" fill="currentColor"><rect x="2" y="2" width="5" height="5" rx="1" /><rect x="9" y="2" width="5" height="5" rx="1" /><rect x="2" y="9" width="5" height="5" rx="1" /><rect x="9" y="9" width="5" height="5" rx="1" /></svg>
          </button>
          <button :class="{ on: infoView === 'list' }" title="列表" @click="infoView = 'list'">
            <svg viewBox="0 0 16 16" fill="currentColor"><rect x="2" y="3" width="2" height="2" rx=".5" /><rect x="6" y="3.5" width="8" height="1" rx=".5" /><rect x="2" y="7" width="2" height="2" rx=".5" /><rect x="6" y="7.5" width="8" height="1" rx=".5" /><rect x="2" y="11" width="2" height="2" rx=".5" /><rect x="6" y="11.5" width="8" height="1" rx=".5" /></svg>
          </button>
        </span>
      </template>

      <template v-else-if="infoTab === 'chess'">
        <span class="ia-h1">{{ chessFiltered.length }} 名干员</span>
        <span class="ia-sub">{{ chessHasFilter ? `共 ${chessRows.length}` : (chessFile?.seasonName ?? "") }}</span>
        <span class="grow" />
        <button v-if="chessHasFilter" class="ia-clear" title="清空筛选" @click="clearChessFilter">清空</button>
        <span class="ia-view">
          <button :class="{ on: infoView === 'grid' }" title="网格" @click="infoView = 'grid'">
            <svg viewBox="0 0 16 16" fill="currentColor"><rect x="2" y="2" width="5" height="5" rx="1" /><rect x="9" y="2" width="5" height="5" rx="1" /><rect x="2" y="9" width="5" height="5" rx="1" /><rect x="9" y="9" width="5" height="5" rx="1" /></svg>
          </button>
          <button :class="{ on: infoView === 'list' }" title="列表" @click="infoView = 'list'">
            <svg viewBox="0 0 16 16" fill="currentColor"><rect x="2" y="3" width="2" height="2" rx=".5" /><rect x="6" y="3.5" width="8" height="1" rx=".5" /><rect x="2" y="7" width="2" height="2" rx=".5" /><rect x="6" y="7.5" width="8" height="1" rx=".5" /><rect x="2" y="11" width="2" height="2" rx=".5" /><rect x="6" y="11.5" width="8" height="1" rx=".5" /></svg>
          </button>
        </span>
      </template>

      <template v-else-if="infoTab === 'records'">
        <!-- 记录页只剩「历史」两层（ADR-0177）：列表 → 详情，详情里一枚返回键。
             「本局」那段旧视图已经删掉；标题自己说清现在在哪一层。 -->
        <button
          v-if="recView === 'detail'"
          class="ia-back"
          title="回到对局历史列表"
          @click="openHistoryList"
        >
          ‹ 返回列表
        </button>
        <span class="ia-h1">历史记录</span>
        <span class="grow" />
      </template>

      <template v-else>
        <span class="ia-h1">内存转储</span>
        <span class="ia-sub">开发构建</span>
        <span class="grow" />
      </template>
    </div>

    <!-- 拖动柄是首卡块头，可这两屏还没画卡片 —— 这一行临时兼任（且只有它，窗口不会搬不动）。
         加载 / 失败两屏不会出现在对局中，这里的拖动同样走 `hud_drag`。 -->
    <p v-if="loadError" class="hud-error" @pointerdown="dragLive" @pointerup="endDrag" @pointercancel="endDrag" @lostpointercapture="endDrag">加载失败：{{ loadError }}</p>
    <p v-else-if="!loaded" class="hud-loading" @pointerdown="dragLive" @pointerup="endDrag" @pointercancel="endDrag" @lostpointercapture="endDrag">加载中…</p>

    <template v-else>
      <!-- 实机状态那一行 2026-11-24 删了（ADR-0049）：阶段 / 倒计时在「游戏状态」的标题栏，
           生命 / 漏怪在「对局记录」里各有位置，同一份数字不再画两遍。内核 `statusViewOf`
           没删 —— 「内存转储（临时）」把它当一行文本打出来，排查时还看得到。 -->



      <!-- ① 本局首领（用户 2026-12-06：放到第一个）：游戏里看不到名字 / 头像 / 四维；
           隐藏首领第 15 回合才出现（ADR-0093）。折叠走块头右侧那枚箭头（ADR-0098：块头本身是拖动柄）。 -->
      <section v-if="showsHere('status') && liveCardOn('boss')" class="hud-boss ia-section">
        <div class="st-block">
          <!-- 这一条块头同时是**窗口拖动柄**：拖动交给 Rust（`hud_drag`，不要求窗口激活），
               折叠是右边那枚 `st-fold`。 -->
          <div
            class="st-bh is-drag"
            :class="{ shut: shut('boss') }"
            @pointerdown="dragLive" @pointerup="endDrag" @pointercancel="endDrag" @lostpointercapture="endDrag"
          >
            <b>本局首领</b>
            <span class="st-bh-end">
              <i>{{ run.bossId ? bossName(run.bossId) : "待识别" }}</i>
              <button
                class="st-fold"
                :title="shut('boss') ? '展开' : '折叠'"
                @click="toggleLiveBlock('boss')"
              >
                <span class="st-chev" />
              </button>
            </span>
          </div>
          <div v-show="!shut('boss')" class="st-bosses" :class="{ two: hiddenBossRevealed }">
            <button
              class="st-boss is-mine"
              :class="{ empty: !runBossEnemyId }"
              :title="run.bossId ? `本局首领：${bossLabel(run.bossId)}` : '本局首领还没读到'"
              @click="openBoss"
            >
              <span class="st-boss-top">
                <EnemyAvatar
                  v-if="runBossEnemyId"
                  :id="runBossEnemyId"
                  :name="bossName(run.bossId)"
                  class="st-boss-face"
                />
                <span v-else class="st-boss-face st-boss-none">?</span>
                <span class="st-boss-text">
                  <b class="st-boss-name">{{ run.bossId ? bossName(run.bossId) : "—" }}</b>
                  <span class="st-boss-meta">{{ runBossHidden ? HIDDEN_BOSS_LABEL : "最终领袖" }}</span>
                </span>
                <span
                  v-if="runBossEnemyId && cardOverrideOf(runBossEnemyId)"
                  class="st-ov"
                  :title="overrideTipText(cardOverrideOf(runBossEnemyId ?? ''))"
                >{{ OVERRIDE_BADGE }}</span>
              </span>
              <!-- 四维：游戏里看不到，和出怪卡同一套 2×2 小格（宽的时候自动铺四列） -->
              <span v-if="runBossEnemyId" class="st-boss-stats">
                <span v-for="s in statCellsOf(runBossEnemyId)" :key="s.k" class="st-stat" :title="s.tip">
                  <span class="k">{{ s.k }}</span><span class="v">{{ s.v }}</span>
                </span>
              </span>
            </button>
            <button
              v-if="hiddenBossRevealed"
              class="st-boss is-hidden"
              :class="{ empty: !hiddenBossEnemyId }"
              :title="
                hiddenBossId
                  ? `本局隐藏首领：${bossLabel(hiddenBossId)}`
                  : '本局隐藏首领还未知（回合 15 那枚「隐秘核心」）'
              "
              @click="openHiddenBoss"
            >
              <span class="st-boss-top">
                <EnemyAvatar
                  v-if="hiddenBossEnemyId"
                  :id="hiddenBossEnemyId"
                  :name="bossName(hiddenBossId)"
                  class="st-boss-face"
                />
                <span v-else class="st-boss-face st-boss-none">?</span>
                <span class="st-boss-text">
                  <b class="st-boss-name">{{ hiddenBossId ? bossName(hiddenBossId) : "？？？" }}</b>
                  <span class="st-boss-meta">{{ HIDDEN_BOSS_LABEL }}</span>
                </span>
                <span
                  v-if="hiddenBossEnemyId && cardOverrideOf(hiddenBossEnemyId)"
                  class="st-ov"
                  :title="overrideTipText(cardOverrideOf(hiddenBossEnemyId ?? ''))"
                >{{ OVERRIDE_BADGE }}</span>
              </span>
              <span v-if="hiddenBossEnemyId" class="st-boss-stats">
                <span v-for="s in statCellsOf(hiddenBossEnemyId)" :key="s.k" class="st-stat" :title="s.tip">
                  <span class="k">{{ s.k }}</span><span class="v">{{ s.v }}</span>
                </span>
              </span>
            </button>
          </div>
        </div>
      </section>

      <!-- ② 盟约：**可用 / 禁用两半**，块头右端切换（用户 2026-12-11）。禁用集由抓包 / 内存给，
           HUD 不再手点。块头本身仍可点折叠，折叠交给右端那枚箭头。 -->
      <section v-if="showsHere('bonds') && liveCardOn('bonds')" class="hud-bonds ia-section">
        <div class="st-bh" :class="{ shut: shut('bonds') }" @click="toggleLiveBlock('bonds')">
          <b>盟约</b>
          <span class="st-bh-end">
            <!-- 两档：选中的那一半描金；数字跟着读到的禁用集走，没读到就不写数 -->
            <span class="st-seg">
              <button
                class="st-seg-btn"
                :class="{ on: bondShow === 'usable' }"
                @click.stop="bondShow = 'usable'"
              >
                可用<template v-if="bondsReady"> {{ usableCount }}</template>
              </button>
              <button
                class="st-seg-btn"
                :class="{ on: bondShow === 'banned' }"
                @click.stop="bondShow = 'banned'"
              >
                禁用<template v-if="bondsReady"> {{ bannedCount }}</template>
              </button>
            </span>
            <button
              class="st-fold"
              :title="shut('bonds') ? '展开' : '折叠'"
              @click.stop="toggleLiveBlock('bonds')"
            >
              <span class="st-chev" />
            </button>
          </span>
        </div>
        <div v-show="!shut('bonds')">
          <!-- 禁用集还没读到（准备阶段服务端还没下发）时**不能**把 23 条全列成可用 ——
               用户 2026-11-24 实测：「准备阶段盟约没有正确识别」。这一行就是当时缺的那句话。
               2026-12-06 用户：读不到时**连下面的图标行都不画**（只留这句），读到了才整块出现。 -->
          <p v-if="!bondsReady" class="hud-empty">
            本局禁用盟约还没读到
          </p>
          <template v-else>
            <div v-for="g in bondRows" :key="g.key" class="bond-row">
              <span class="bond-title">
                <HudIcon kind="title" :name="bondGroupIconKey(g.key)" :size="11" />
                {{ g.title }}
              </span>
              <span class="bond-items">
                <span
                  v-for="b in g.items"
                  :key="b.bondId"
                  class="bond"
                  :class="{ banned: bondShow === 'banned' }"
                  :title="bondTipOf(b.bondId, b.name, bondShow === 'banned' ? 'banned' : undefined)"
                >
                  <span v-if="hasHudIcon('bond', b.iconId)" class="bond-disc">
                    <HudIcon kind="bond" :name="b.iconId" :size="18" :transform="bondGlyphTransform(b.bondId)" />
                  </span>
                  {{ b.name }}
                </span>
                <span v-if="!g.items.length" class="hud-empty">{{ bondShow === "usable" ? "全部被禁" : "全部可用" }}</span>
              </span>
            </div>
          </template>
        </div>
      </section>

      <!-- ⓪ 游戏状态（ADR-0044 / ADR-0095）：**两张薄卡 + 统一块头，块头可折叠**。
           块「出现回合」：每类「已记 / 应记」，本回合那一类描金 —— 游戏里不直接给，必须留。
           块「本回合出怪」：名字 + 类别 + ×N + 四维（四维游戏里不直接给，必须留）。
           回合数 / 阶段 / 倒计时不画 —— 游戏自己的 HUD 就有（用户 2026-12-06）。 -->
      <section
        v-if="
          showsHere('status') &&
          (liveCardOn('rounds') || (liveCardOn('mobs') && !bountyPicking))
        "
        class="hud-status ia-section"
      >
        <div v-if="liveCardOn('rounds')" class="st-block">
          <button
            class="st-bh"
            :class="{ shut: shut('rounds') }"
            :title="shut('rounds') ? '展开' : '折叠'"
            @click="toggleLiveBlock('rounds')"
          >
            <b>出现回合</b>
            <span class="st-bh-end">
              <i>本局</i>
              <span class="st-chev" />
            </span>
          </button>
          <div v-show="!shut('rounds')" class="count-strip">
            <span
              v-for="t in counters"
              :key="t.type"
              class="count-item"
              :class="{ done: leftOf(t) === 0, now: t.type === nowType }"
              :title="t.type === nowType ? `本回合（R${countRound}）出的是这一类：${t.name}` : undefined"
            >
              <HudIcon kind="type" :name="t.icon" :size="24" />
              <span class="count-text">
                <span class="count-name">{{ t.short }}</span>
                <b class="count-num">{{ doneOf(t.type) }}<s>/{{ t.slots }}</s></b>
              </span>
            </span>
            <span v-if="!counters.length" class="hud-empty">
              还没读到本局特训敌人
            </span>
          </div>
        </div>

        <div v-if="liveCardOn('mobs') && !bountyPicking" class="st-block">
          <button
            class="st-bh"
            :class="{ shut: shut('mobs') }"
            :title="shut('mobs') ? '展开' : '折叠'"
            @click="toggleLiveBlock('mobs')"
          >
            <b>本回合出怪</b>
            <span class="st-bh-end">
              <i v-if="statusCards.length">{{ statusCards.length }} 种 · {{ statusCardTotal }} 只</i>
              <span class="st-chev" />
            </span>
          </button>
          <div v-show="!shut('mobs')">
            <p v-if="!statusCards.length" class="hud-empty">
              本回合还没有出怪数据
            </p>
            <div v-else class="st-cards">
              <div
                v-for="c in statusCards"
                :key="c.id"
                class="st-card"
                :title="cardTitle(c)"
                role="button"
                @click="openDetail(c.id)"
              >
                <span class="st-top">
                  <EnemyAvatar :id="c.id" :name="nameOf(c.id)" class="st-face" />
                  <span class="st-title">
                    <span class="st-name">{{ nameOf(c.id) }}</span>
                    <span class="st-meta">
                      {{ cardKindTextOf(c.kind) }} · {{ attackStyleTextOf(c.id) }}
                      <template v-if="flyOf(c.id) === true"> · 飞行</template>
                    </span>
                  </span>
                  <!-- 白值被关卡 / 模式覆盖过（ADR-0205）：卡上标一枚「覆盖」，悬停写清哪一格与出处 -->
                  <span
                    v-if="cardOverrideOf(c.id)"
                    class="st-ov"
                    :title="overrideTipText(cardOverrideOf(c.id))"
                  >{{ OVERRIDE_BADGE }}</span>
                  <b class="st-count" :class="{ live: c.src === 'live' }" :title="countSourceOf(c)">
                    ×{{ c.count }}
                  </b>
                  <span
                    v-if="c.liveCount !== null && c.liveCount !== c.count"
                    class="st-count-diff"
                    :title="countSourceOf(c)"
                  >
                    ≠
                  </span>
                  <!-- 飞行怪才有「上屏」：把这只的入场路线画到游戏画面上（ADR-0071）。再点一次收起。
                       没标定 / 首领关（14–15）/ 还没认出战场时不给按钮：点了也画不出来 -->
                  <button
                    v-if="flyOf(c.id) === true && overlayReady"
                    class="st-route"
                    :class="{ on: overlayEnemy === c.id }"
                    :title="overlayEnemy === c.id ? '收起游戏画面上的路线' : '把这只的入场路线画到游戏画面上'"
                    @click.stop="toggleRouteOverlay(c.id)"
                  >
                    路线
                  </button>
                </span>
                <span class="st-stats">
                  <span v-for="s in statCellsOf(c.id)" :key="s.k" class="st-stat" :title="s.tip">
                    <span class="k">{{ s.k }}</span>
                    <span class="v">{{ s.v }}</span>
                  </span>
                </span>
              </div>
            </div>
          </div>
        </div>
      </section>

      <!-- 信息窗的滚动区（ADR-0092 §2）：应用栏 / Tab / 工具栏固定，只有这里滚 ——
           否则滚动条挂在根元素上，一出现就把整条头部挤窄 12px（切 Tab 时肉眼可见地跳）。 -->
      <div class="ia-body">
      <!-- ③ 敌人图鉴（ADR-0092）：筛选条 + 平铺网格 / 列表。**不再「点开一类再展开」** ——
           类型是筛选条件，不是一级目录；点一个敌人 → 详情卡（飞行敌人的入场路线在那儿）。
           本局首领 / 隐藏首领由抓包与内存填（`HudRun` / `SceneGameData`），HUD 里没有手填入口。 -->
      <section v-if="showsHere('enemies') && infoTab === 'enemies'" class="hud-enemies ia-section">
        <div class="ia-filters">
          <button class="ia-chip" :class="{ on: infoEnemyType === 'ALL' }" @click="infoEnemyType = 'ALL'">
            全部
          </button>
          <button
            v-for="t in dexTypes"
            :key="t.type"
            class="ia-chip"
            :class="{ on: infoEnemyType === t.type }"
            :title="`${t.name}：${t.description}（${t.type === SPECIAL_ENEMY_TYPE ? '固定' : '随机池'}）`"
            @click="infoEnemyType = t.type"
          >
            <HudIcon kind="type" :name="t.icon" :size="18" />
            {{ t.short }}
          </button>
          <button class="ia-chip" :class="{ on: infoEnemyType === 'BOSS' }" @click="infoEnemyType = 'BOSS'">
            <BossGlyph class="ia-boss-chip" :kind="runBossHidden ? 'hidden' : 'boss'" :size="16" />
            首领
          </button>
        </div>

        <div v-if="infoView === 'grid' && infoEnemyTiles.length" class="ia-grid">
          <button
            v-for="e in infoEnemyTiles"
            :key="e.id"
            class="ia-tile"
            :class="{ mine: e.mine }"
            :title="e.title"
            @click="openDetail(e.id, 'dex')"
          >
            <EnemyAvatar :id="e.id" :name="e.name" class="ia-tile-img" />
            <span v-if="e.index" class="ia-tile-badge">{{ e.index }}</span>
            <span class="ia-tile-name">{{ e.name }}</span>
            <span v-if="e.mine" class="ia-tile-mine">本局</span>
          </button>
        </div>

        <div v-else-if="infoView === 'list' && infoEnemyTiles.length" class="ia-rows">
          <!-- 首领按「最终领袖 / 隐秘核心」分组（用户 2026-12-07：「普通 boss 和隐秘核心的分组没了」）；
               其他类型只有一个无标题组，不额外占高度 -->
          <template v-for="sec in infoEnemySections" :key="sec.key">
            <p v-if="sec.title" class="ia-group-h" :class="{ hidden: sec.hidden }">{{ sec.title }}</p>
            <button
              v-for="e in sec.list"
              :key="e.id"
              class="ia-row"
              :title="e.title"
              @click="openDetail(e.id, 'dex')"
            >
              <EnemyAvatar :id="e.id" :name="e.name" class="ia-row-img" />
              <span class="ia-row-main">
                <span class="ia-row-title">{{ e.name }}</span>
                <span class="ia-row-meta">{{
                  e.boss ? (e.mine ? "首领 · 本局" : "首领") : e.typeShort || "特训敌人"
                }}</span>
              </span>
              <span class="ia-row-end">{{ e.index }}<span class="ia-chev">›</span></span>
            </button>
          </template>
        </div>

        <p v-else-if="!infoEnemyTiles.length" class="ia-empty">
          <b>还没读到敌人数据</b>
          <span>等这一局的开局常量到了就有了</span>
        </p>
      </section>

      <!-- ③+ 棋子图鉴（ADR-0089）：一格一名干员，点开看这一枚的模式内数据。筛选 / 视图
           都由外壳的工具栏与筛选条驱动（ADR-0092），组件里那一行不再出现。 -->
      <section v-if="showsHere('chess') && infoTab === 'chess'" class="hud-chess ia-section">
        <!-- 筛选条：等阶常驻（一行放得下），核心 / 附加盟约收成两枚胶囊 ——
             15 个附加盟约摊开要 2~3 行，而这条是 sticky 的，会一直吃掉正文高度（用户 2026-12-06 选 A）。 -->
        <div class="ia-filters">
          <span class="ia-pills">
            <button
              class="ia-pill"
              :class="{ on: chessOpenGroup === 'tier' || chessTier !== 0 }"
              :title="`等阶：${chessTier ? ROMAN_TIER[chessTier] : '全部'}`"
              @click="chessOpenGroup = chessOpenGroup === 'tier' ? null : 'tier'"
            >
              等阶 · {{ chessTier ? ROMAN_TIER[chessTier] : "全部" }}
              <svg class="ia-chev" :class="{ up: chessOpenGroup === 'tier' }" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true">
                <path d="M4.5 6.5 8 10 11.5 6.5" />
              </svg>
            </button>
            <button
              class="ia-pill"
              :class="{ on: chessOpenGroup === 'core' || chessCorePicked.length }"
              :title="chessCorePicked.length ? `核心盟约：${chessCorePicked.join(' / ')}` : '按核心盟约过滤'"
              @click="chessOpenGroup = chessOpenGroup === 'core' ? null : 'core'"
            >
              {{ pillText("核心", chessCorePicked) }}
              <svg class="ia-chev" :class="{ up: chessOpenGroup === 'core' }" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true">
                <path d="M4.5 6.5 8 10 11.5 6.5" />
              </svg>
            </button>
            <button
              class="ia-pill"
              :class="{ on: chessOpenGroup === 'add' || chessAddPicked.length }"
              :title="chessAddPicked.length ? `附加盟约：${chessAddPicked.join(' / ')}` : '按附加盟约过滤'"
              @click="chessOpenGroup = chessOpenGroup === 'add' ? null : 'add'"
            >
              {{ pillText("附加", chessAddPicked) }}
              <svg class="ia-chev" :class="{ up: chessOpenGroup === 'add' }" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true">
                <path d="M4.5 6.5 8 10 11.5 6.5" />
              </svg>
            </button>
          </span>

          <!-- 展开的那一组：chips 换行铺开（不横滚）；组内多选 = **交集**（要同时具备）。
               它长在筛选条**里面**（用户 2026-12-09：过滤 tag 要和过滤列表在一起，不放进图鉴条目区）——
               整行铺在胶囊下面、共用同一块底与下边框，条目区从筛选条下面才开始。 -->
          <div v-if="chessOpenGroup" class="ia-chipgroup">
            <template v-if="chessOpenGroup === 'tier'">
              <!-- 等阶是单选：一枚干员最多两档，取交集只会得到空集 -->
              <button class="ia-chip" :class="{ on: chessTier === 0 }" @click="chessTier = 0">全部</button>
              <button
                v-for="t in 6"
                :key="t"
                class="ia-chip"
                :class="{ on: chessTier === t }"
                @click="chessTier = t"
              >
                {{ ROMAN_TIER[t] }}
              </button>
            </template>
            <template v-else-if="chessOpenGroup === 'core'">
              <button
                v-for="o in chessCoreOptions"
                :key="o.id"
                class="ia-chip"
                :class="{ on: chessCore.includes(o.id) }"
                @click="pickChessCore(o.id)"
              >
                {{ o.name }}
              </button>
              <button
                class="ia-chip"
                :class="{ on: chessNoCore }"
                title="没有阵营盟约的干员"
                @click="toggleChessNoCore"
              >
                无核心
              </button>
            </template>
            <template v-else>
              <button
                v-for="o in chessAddOptions"
                :key="o.id"
                class="ia-chip"
                :class="{ on: chessAdd.includes(o.id) }"
                @click="chessAdd = togglePick(chessAdd, o.id)"
              >
                {{ o.name }}
              </button>
            </template>
            <span class="grow" />
            <button
              v-if="chessOpenGroup === 'tier' ? chessTier !== 0 : chessOpenGroup === 'core' ? chessCorePicked.length : chessAddPicked.length"
              class="ia-clear"
              @click="
                chessOpenGroup === 'tier'
                  ? (chessTier = 0)
                  : chessOpenGroup === 'core'
                    ? ((chessCore = []), (chessNoCore = false))
                    : (chessAdd = [])
              "
            >
              清空
            </button>
          </div>
        </div>
        <ChessDex
          :chesses="chessFile"
          :garrisons="garrisonsFile"
          :constants="constants"
          shell
          standalone
          :view="infoView"
          :tier="chessTier"
          :cores="chessCore"
          :adds="chessAdd"
          :no-core="chessNoCore"
          :bonus-map="config.chessBonus ?? {}"
          @bonus-change="setChessBonus"
        />
      </section>

      <!-- ③-2 输出（ADR-0116 / 0129 / 0176）：**一张卡、一个切换按钮**（桌面；OBS 页不显示切换，ADR-0230） ——
           上半是游戏自己保留的**干员榜单前三**（对领袖伤害最高的三名，`bossDamageList` 恒 3 条，
           名单会随排名换人；每人的总伤害另有一格 `bossDamageRatio`），
           下半是**我方**每名干员的总输出（含小怪，`BattleStats.charAdvancedStats`，换回合清表）。
           两截共用卡头那一档 `liveMetric`（总伤害 / DPS），DPS 分母是本场游戏钟（ADR-0163）。
           **联防阶段（state 5 = HELP_BATTLE）不画我方那截**（ADR-0129）：那一段队友的干员会整队
           站到你场上，客户端报的行既不是你的、也不是稳定可分的。 -->
      <section
        v-if="
          showsHere('output') &&
          liveCardOn('output') &&
          (bossDmgRows.length || (liveOutputRows.length && !inHelpBattle)) &&
          (!IS_OBS || bossRound)
        "
        class="hud-output ia-section"
      >
        <div class="st-block">
          <!-- 块头 = 标题 + 右端「总伤害 / DPS」两档（桌面；OBS 页不显示切换，ADR-0230）+ 折叠箭头（ADR-0179）：
               切换不再占正文一行，游戏时长也不上屏（DPS 的分母仍留在悬停里说明）。
               OBS 首领回合在数值格同格并排写 `xxw|xxw/s`，普通回合只写总伤。 -->
          <div class="st-bh" :class="{ shut: shut('output') }" @click="toggleLiveBlock('output')">
            <b>输出</b>
            <span class="st-bh-end">
              <span v-if="!IS_OBS" class="st-seg">
                <button
                  class="st-seg-btn"
                  :class="{ on: liveMetric === 'damage' }"
                  @click.stop="liveMetric = 'damage'"
                >
                  总伤害
                </button>
                <button
                  class="st-seg-btn"
                  :class="{ on: liveMetric === 'dps' }"
                  @click.stop="liveMetric = 'dps'"
                >
                  DPS
                </button>
              </span>
              <i v-if="bossDmgRows.length"
                >R{{ bossDmgRound }} · 领袖总生命 {{ bossDmgHp ? compactStat(bossDmgHp) : "未读到" }}</i
              >
              <i v-else-if="IS_OBS && bossRound"
                >R{{ liveOutputRound }} · {{ obsOutputDual(liveOutputTotal, liveOutputTotalDps) }}</i
              >
              <i v-else
                >R{{ liveOutputRound }} ·
                {{ liveMetric === "dps" ? "DPS" : "合计" }}
                {{
                  liveMetric === "dps"
                    ? liveBattleSecs > 0
                      ? compactStat(liveOutputTotalDps)
                      : "—"
                    : compactStat(liveOutputTotal)
                }}</i
              >
              <button
                class="st-fold"
                :title="shut('output') ? '展开' : '折叠'"
                @click.stop="toggleLiveBlock('output')"
              >
                <span class="st-chev" />
              </button>
            </span>
          </div>
          <div v-show="!shut('output')" class="bd-rows">
            <!-- 上半：对领袖输出（榜单前三） -->
            <template v-if="bossDmgRows.length">
              <p class="bd-sub">对领袖 · 榜单前三</p>
              <div
                v-for="r in bossDmgList"
                :key="r.key"
                class="bd-row"
                :class="{ self: r.self, top: r.rank <= 3 }"
              >
                <span class="bd-rank">{{ r.rank }}</span>
                <span class="bd-face" :class="{ elite: r.golden }">
                  <img
                    v-if="r.charId && !badAvatars.has(r.charId)"
                    :src="`/avatar/${r.charId}.png`"
                    alt=""
                    loading="lazy"
                    @error="markAvatarMissing(r.charId)"
                  />
                  <span v-else>{{ unitInitial(r.name) }}</span>
                </span>
                <span class="bd-name">
                  {{ r.name }}
                  <em v-if="!r.self">P{{ r.uid }}</em>
                </span>
                <b class="bd-dmg">{{ liveOutputDmgText(r) }}</b>
                <span class="bd-pct">{{ r.pct.toFixed(1) }}%</span>
              </div>
            </template>

            <!-- 下半：我方每名干员的总输出（含小怪） -->
            <template v-if="liveOutputRows.length && !inHelpBattle">
              <p class="bd-sub" :title="outputScopeTip">
                我方 {{ liveOutputRows.length }} 名 ·
                <template v-if="IS_OBS">
                  对领袖合计 {{ obsOutputDual(liveOutputTotal, liveOutputTotalDps) }}
                </template>
                <template v-else>
                  {{ liveOutputLabel }}
                  {{
                    liveMetric === "dps"
                      ? liveBattleSecs > 0
                        ? compactStat(liveOutputTotalDps)
                        : "—"
                      : compactStat(liveOutputTotal)
                  }}
                </template>
              </p>
              <div
                v-for="r in liveOutputRows"
                :key="r.key ?? r.charId"
                class="bd-row"
                :class="{ top: r.rank <= 3, 'has-tip': r.dmgSlices.length > 0 }"
                :title="r.dmgSlices.length ? undefined : r.tip"
                :tabindex="r.dmgSlices.length ? 0 : undefined"
                @pointerenter="showLiveDmgTip($event, r)"
                @pointerleave="hideDmgTip"
                @focus="showLiveDmgTip($event, r)"
                @blur="hideDmgTip"
              >
                <span class="bd-rank">{{ r.rank }}</span>
                <span class="bd-face">
                  <img
                    v-if="!badAvatars.has(r.charId)"
                    :src="`/avatar/${r.charId}.png`"
                    alt=""
                    loading="lazy"
                    @error="markAvatarMissing(r.charId)"
                  />
                  <span v-else>{{ unitInitial(r.name) }}</span>
                </span>
                <span class="bd-name">
                  {{ r.name }}
                  <em v-if="r.copies > 1">×{{ r.copies }}</em>
                </span>
                <b class="bd-dmg">{{ liveOutputDmgText(r) }}</b>
                <span class="bd-pct">{{ r.pct.toFixed(1) }}%</span>
              </div>
            </template>
          </div>
        </div>
      </section>

      <!-- ⑤ 悬赏（ADR-0040 / ADR-0057）：**自己一块组件**（用户 2026-11-23：「悬赏信息单独一块，
           不要放到敌人信息里」）。两段，来源完全不同，别混：
             ① **本回合**（内存，ADR-0057）：`preparationStatus.effectEnemies` 里这一回合
                因悬赏额外加来的怪（R9 的小 boss、R11 可能加的那只）—— 原来缺的就是这一段，
                于是组件以前只在「识别」过之后才出现，实机打着打着根本看不到它（用户 2026-11-25）。
             ② **可选**（抓包，ADR-0061）：`302.specialPreparation` 下发的 6 张卡，按 `slotId` 摆。
                **不再走 OCR**（用户 2026-11-28 定稿）—— `unitId` 就是载荷键，查表得卡面。
           两段都空、又不在悬赏档就**整块不画**（实况窗上不占位）。 -->
      <section
        v-if="
          showsHere('bounty') &&
          liveCardOn('bounty') &&
          ((bountyStateOpen && bountyNow.length) ||
            (bountyStateOpen && !bountyOfferOpen && bountyMineShow.length) ||
            (bountyStateOpen && bountyPicks.length) ||
            (bountyOfferOpen && (bountyOffer.length || bountyOther)) ||
            bountyExtraOfRound(bountyRoundNow))
        "
        class="hud-bounty"
      >
        <button
          class="st-bh"
          :class="{ shut: shut('bounty') }"
          :title="shut('bounty') ? '展开' : '折叠'"
          @click="toggleLiveBlock('bounty')"
        >
          <b>悬赏</b>
          <span class="st-bh-end">
            <i>{{ bountyHead }}</i>
            <span class="st-chev" />
          </span>
        </button>
        <div v-show="!shut('bounty')">
        <!-- 卡面 **就是出怪卡那张卡**（用户 2026-12-06：「悬赏卡的样式没有和敌人卡对齐」）：
             同一套 `.st-*` 结构 —— 28 头像 + 名字 + 第二行小字 + 右边 ×N，下面 2×2 四维
             （标签压暗、数值同字号同色）。`.bounty-card` 只剩外壳与三处描边变体。
             两列（三列里连名字都放不下，让步之后的卡面更挤，用户当天定两列）。 -->
        <!-- ① 本回合（内存）：**这一回合真的会来**的那几只。`×N` 和出怪卡同一枚（>1 才画）。 -->
        <span v-if="bountyStateOpen && bountyNow.length" class="bounty-grid">
          <button
            v-for="o in bountyNow"
            :key="`now-${o.enemyId}`"
            class="bounty-card now"
            :title="o.title"
            @click="openDetail(o.enemyId)"
          >
            <span class="st-top">
              <EnemyAvatar :id="o.enemyId" :name="o.name" class="st-face" />
              <span class="st-title">
                <span class="st-name">{{ o.name }}</span>
                <!-- 第二行小字与出怪卡同口径（ADR-0175 / 0170）：写这只怪的**攻击性**
                     （远程带半径），不再写「本回合额外」—— 那句话在悬停里（`o.title`）仍写着。 -->
                <span class="st-meta">{{ attackStyleTextOf(o.enemyId) }}</span>
              </span>
              <span v-if="o.override" class="st-ov" :title="overrideTipText(o.override)">{{
                OVERRIDE_BADGE
              }}</span>
              <b v-if="o.count > 1" class="st-count">×{{ o.count }}</b>
              <!-- 悬赏里的**飞行怪**也要能「上屏」：和出怪卡同一枚 chip（ADR-0071） -->
              <span
                role="button"
                tabindex="0"
                v-if="flyOf(o.enemyId) === true && overlayReady"
                class="st-route"
                :class="{ on: overlayEnemy === o.enemyId }"
                :title="overlayEnemy === o.enemyId ? '收起游戏画面上的路线' : '把这只的入场路线画到游戏画面上'"
                @click.stop="toggleRouteOverlay(o.enemyId)"
                >
                路线
              </span>
            </span>
            <span class="st-stats">
              <span v-for="s in o.stats" :key="s.k" class="st-stat" :title="s.tip">
                <span class="k">{{ s.k }}</span><span class="v">{{ s.v }}</span>
              </span>
            </span>
          </button>
        </span>
        <!-- ①-2 **谁选了第几张**（用户 2026-11-27：「补上『谁选了第几张』的直接答案」）：
             来自抓包 `302.specialPreparation.playersQueue`（+ `332` 增量），抓不到再退回内存
             `playersQueue[].choice`。是**直接读**的，不是靠「因悬赏多了什么怪」反推 ——
             所以纯增益类（加钱 / 加属性）的悬赏也在这里。 -->
        <p v-if="bountyStateOpen && bountyPicks.length" class="bounty-picks">
          <span class="bounty-picks-h">
            {{ bountyCoop ? "合作选卡" : "选卡" }}
          </span>
          <span
            v-for="p in bountyPicks"
            :key="`pick-${p.uid}`"
            class="bounty-pick"
            :class="{ dim: !p.chosen }"
            :title="p.tip"
          >
            <template v-if="IS_OBS">P{{ p.uid }}：{{ p.title }}</template>
            <template v-else>{{ p.uid }} 号：{{ p.title }}</template>
          </span>
        </p>
        <!-- ①-3 **你自己选的那张**（用户 2026-11-29）：选卡那一屏关了、这一档还没打完时，
             候选整组已经收起，但你选的那只**下一场还会来**——卡面要一直看得到，**直到出怪回合结束**。
             走抓包的选卡队列 + 载荷查表（不依赖内存：R4 的内存经常读到「额外怪没读到」）。
             **选卡阶段一结束就走到这里**（用户 2026-12-05，ADR-0087）：`2 特训备战 → 3 备战`
             那一拍候选收起，自己的卡和下面那行「选卡」留下。
             读不到当前回合（`bountyRoundNow = 0`，内存那条链断掉）时**不按选择屏时限提前收**：
             只要还在这一局里（`live.scene` 在）就继续挂着 —— 否则正好在出怪那一回合被你弄丢。 -->
        <template
          v-if="
            !bountyOfferOpen &&
            bountyMineShow.length &&
            (bountyStateOpen || (bountyRoundNow === 0 && !!live?.scene))
          "
        >
          <p class="bounty-group">已选 · 你的悬赏</p>
          <span class="bounty-grid">
            <button
              v-for="o in bountyMineShow"
              :key="`mine-${o.entry.key}`"
              class="bounty-card mine"
              :title="
                `${o.entry.title} · ${bountyRoundsText(o.entry)}\n${o.entry.desc}`
              "
              @click="openDetail(o.entry.enemyId)"
            >
              <span class="st-top">
                <EnemyAvatar :id="o.entry.enemyId" :name="o.entry.enemyName" class="st-face" />
                <span class="st-title">
                  <span class="st-name">{{ o.entry.enemyName || o.entry.title }}</span>
                  <span class="st-meta">已选 · {{ attackStyleTextOf(o.entry.enemyId) }}</span>
                </span>
                <span v-if="o.override" class="st-ov" :title="overrideTipText(o.override)">{{
                  OVERRIDE_BADGE
                }}</span>
                <span
                  role="button"
                  tabindex="0"
                  v-if="flyOf(o.entry.enemyId) === true && overlayReady"
                  class="st-route"
                  :class="{ on: overlayEnemy === o.entry.enemyId }"
                  :title="overlayEnemy === o.entry.enemyId ? '收起游戏画面上的路线' : '把这只的入场路线画到游戏画面上'"
                  @click.stop="toggleRouteOverlay(o.entry.enemyId)"
                  >
                  路线
                </span>
              </span>
              <span class="st-stats">
                <span v-for="s in o.stats" :key="s.k" class="st-stat" :title="s.tip">
                  <span class="k">{{ s.k }}</span><span class="v">{{ s.v }}</span>
                </span>
              </span>
            </button>
          </span>
        </template>
        <!-- ② 可选（抓包）：抓包给的 6 张，两列 —— 和上面「本回合出怪」同一套卡（`.st-*`），
             连着看两块不再像两个 app。点卡片 = 打开那个敌人的详情卡：
             飞行敌人的入场路线就在那里画（ADR-0037 §6d）；地面那些没有路线可看。
             第二行小字与出怪卡同口径写**攻击性**（ADR-0222），不再写「下一场 / 接下来两场」。
             **选卡阶段一结束就整组收掉**（用户 2026-12-05，ADR-0087）：`2 特训备战` 翻到
             `3 备战` 那一拍就收，不等回合翻页；过了选择回合也收（用户 2026-11-29）。 -->
        <template v-if="bountyOfferOpen && (bountyOffer.length || bountyOther)">
          <p class="bounty-group">
            {{ bountyOffer.length ? `可选（${bountyOffer.length} 张）` : bountyOther ? `本档：${bountyOther.kind}（${bountyOther.count} 项）` : "可选" }}
          </p>
          <span v-if="bountyOffer.length" class="bounty-grid">
            <button
              v-for="o in bountyOffer"
              :key="o.entry.key"
              class="bounty-card"
              :class="{ mine: isMineCard(o.entry.key) }"
              :title="
                `${o.entry.title} · ${bountyRoundsText(o.entry)}\n${o.entry.desc}`
              "
              @click="openDetail(o.entry.enemyId)"
            >
              <span class="st-top">
                <EnemyAvatar :id="o.entry.enemyId" :name="o.entry.enemyName" class="st-face" />
                <!-- 卡上**不挂任何机动标记**：飞行与否只影响悬停提示和点开后的路线块，不在卡面占位。 -->
                <span class="st-title">
                  <span class="st-name">{{ o.entry.enemyName }}</span>
                  <span class="st-meta">{{ attackStyleTextOf(o.entry.enemyId) }}</span>
                </span>
                <span v-if="o.override" class="st-ov" :title="overrideTipText(o.override)">{{
                  OVERRIDE_BADGE
                }}</span>
                <!-- 悬赏候选里的飞行怪：直接把入场路线画到游戏画面上（与出怪卡同一枚 chip） -->
                <span
                  role="button"
                  tabindex="0"
                  v-if="flyOf(o.entry.enemyId) === true && overlayReady"
                  class="st-route"
                  :class="{ on: overlayEnemy === o.entry.enemyId }"
                  :title="overlayEnemy === o.entry.enemyId ? '收起游戏画面上的路线' : '把这只的入场路线画到游戏画面上'"
                  @click.stop="toggleRouteOverlay(o.entry.enemyId)"
                  >
                  路线
                </span>
              </span>
              <!-- 四维是**加成后**的值（模式 × 回合）；悬停给图鉴原值与倍数 -->
              <span class="st-stats">
                <span v-for="s in o.stats" :key="s.k" class="st-stat" :title="s.tip">
                  <span class="k">{{ s.k }}</span><span class="v">{{ s.v }}</span>
                </span>
              </span>
            </button>
          </span>
          <!-- **非悬赏档**（R11 的装备 / 策略奖励，ADR-0068）：和悬赏候选同一套网格。
               装备画客户端图标（`HudIcon kind="item"`，键 = `trapChesses.charId`）+ 名字 + 类型/阶数；
               策略奖励没有图，头像位写一个「策」，悬停给卡面正文。点不开详情（那不是敌人）。 -->
          <span v-else-if="bountyOtherSlots.length" class="bounty-grid">
            <span v-for="o in bountyOtherSlots" :key="`other-${o.key}`" class="bounty-card other" :title="o.tip">
              <span class="st-top">
                <span class="st-face bounty-glyph">
                  <HudIcon v-if="o.icon && hasHudIcon('item', o.icon)" kind="item" :name="o.icon" :size="28" />
                  <template v-else>{{ o.glyph }}</template>
                </span>
                <span class="st-title">
                  <span class="st-name">{{ o.label }}</span>
                  <span v-if="o.meta" class="st-meta">{{ o.meta }}</span>
                </span>
              </span>
            </span>
          </span>
          <p v-else-if="bountyOther" class="hud-empty">
            R{{ bountyOther.round }} · {{ bountyOther.count }} 项未识别
          </p>
          <p v-else class="hud-empty">还没收到悬赏候选</p>
        </template>
        </div>
      </section>

      <!-- ④ 对局历史（ADR-0065 / ADR-0177）：**只剩历史**两层 —— `list` = 以前每一局的列表
           （扫 `matches\`）；`detail` = 其中某一局（卡片数据来自落盘那份 JSON）。
           原来那段「本局」视图（Rust 点读循环攒的实时记录）已经删掉：实时的那份在实况窗
           「输出」卡上，记录页只负责回看。 -->
      <section v-if="showsHere('records') && infoTab === 'records'" class="hud-records ia-section">
        <!-- 标题行与其它块同一套（`.section-head`）：左边一枚暗金竖线 + 标题，右边一行小字摘要。
             这一块没有专用的客户端字形（台账里 `title` 只有 enemy / perm-bond / temp-bond），所以不画图标。 -->
        <div class="section-head">
          <span class="section-title">对局历史</span>
          <span class="grow" />
          <span v-if="recView === 'list'" class="section-meta">已经落盘的每一局</span>
        </div>

        <!-- 历史列表：读盘、分组、点开、删除都在那个组件里 -->
        <HistoryList
          v-if="recView === 'list'"
          :reload-tick="histTick"
          :boss-of="bossName"
          :band-of="bandInfoOf"
          :type-of="enemyTypeInfo"
          @open="openHistory"
        />

        <template v-else>
          <!-- 详情自己那一段头（ADR-0109 / ADR-0110）：时间 / 结果 / 时长 + 首领 / 隐藏首领 +
               特训类型，能配图标的一律配客户端图标；战场 / 模式 / 规模压成最后一行小字。 -->
          <div v-if="recView === 'detail'" class="rec-detail-head">
            <div class="rdh-top">
              <span class="rdh-when">{{ histStamp }}</span>
              <!-- 结算结论（ADR-0174 / 0180）：`回合 N 通过 / 失败`，**放在奖杯左边** -->
              <span
                v-if="histSettleText"
                class="rdh-settle"
                :class="{ fail: histSettleFail }"
                :title="`本局结算：${histSettleText}`"
              >
                {{ histSettleText }}
              </span>
              <TrophyBadge v-if="recTrophy" :count="recTrophy" :size="14" />
              <span v-if="histDuration" class="rdh-dur">{{ histDuration }}</span>
              <span class="grow" />
              <button
                class="rdh-del"
                :class="{ arming: histDeleteArmed }"
                :title="histDeleteArmed ? '再点一次就删掉这份记录（不可恢复）' : '删除这份记录（需要点两次）'"
                @click="askDeleteHist"
              >
                {{ histDeleteArmed ? '确认删除' : '删除' }}
              </button>
            </div>

            <div class="rdh-body">
              <div class="rdh-left">
                <div class="rdh-facts">
                  <button
                    v-if="histBoss"
                    class="rdh-fact rdh-fact-btn"
                    :disabled="!histBossEnemyId"
                    :title="histBossEnemyId ? `查看 ${histBoss} 的敌人详情` : histBoss"
                    @click="histBossEnemyId && openDetail(histBossEnemyId, 'dex')"
                  >
                    <EnemyAvatar
                      v-if="histBossEnemyId"
                      :id="histBossEnemyId"
                      :name="histBoss"
                      class="rdh-fact-img"
                    />
                    <BossGlyph v-else kind="boss" :size="16" />
                    {{ histBoss }}
                  </button>
                  <button
                    v-if="histHidden"
                    class="rdh-fact rdh-fact-btn hidden"
                    :disabled="!histHiddenEnemyId"
                    :title="
                      histHiddenEnemyId
                        ? `隐藏首领：${histHidden}（点开看详情）`
                        : `隐藏首领：${histHidden}`
                    "
                    @click="histHiddenEnemyId && openDetail(histHiddenEnemyId, 'dex')"
                  >
                    <EnemyAvatar
                      v-if="histHiddenEnemyId"
                      :id="histHiddenEnemyId"
                      :name="histHidden"
                      class="rdh-fact-img"
                    />
                    <BossGlyph v-else kind="hidden" :size="16" />
                    {{ histHidden }}
                  </button>
                  <span v-if="!histBoss && !histHidden" class="ia-dim">首领未读到</span>
                </div>

                <div class="rdh-types">
                  <span v-for="t in histTypeRows" :key="t.type" class="rdh-type" :title="t.name">
                    <HudIcon kind="type" :name="t.icon" :size="14" />{{ t.short }}
                  </span>
                  <span v-if="!histTypeRows.length" class="ia-dim">特训未读到</span>
                </div>
              </div>

              <!-- 战场用游戏「确认本局信息」页右上角那张常规场地底图（910 × 512）表示，
                   放在首领与特训右侧；没有图才退回末行的编号文字（ADR-0113）。 -->
              <div v-if="histFieldUrl" class="rdh-map" :title="`${histFieldLabel} · 常规场地（回合 1–13）`">
                <img class="rdh-map-img" :src="histFieldUrl" :alt="histFieldLabel" />
              </div>
            </div>

            <!-- **本局盟约**（ADR-0154）：**占满整张详情头的宽度**，形式**与实况窗的盟约盘一致**
                 （`.bond-row` / `.bond-title` / `.bond-items` / `.bond` / `.bond-disc` 整套复用）：
                 分「核心盟约 / 附加盟约」两块，组内**可用在前、禁用在后**（用户 2026-12-10）。
                 可用 = 亮盘青绿 `#0edda8` + 深绿字形；禁用 = 研究里那套不可用盘（暗青 + 浅字 + 贴边浅环），
                 名字一起压暗。数据链：`300.bannedBonds` → 内存 `SceneGameData.bannedBonds` → 记录板抄的那份。 -->
            <div v-if="histBondGroups.length" class="rdh-bonds">
              <div v-for="g in histBondGroups" :key="`bond-${g.key}`" class="bond-row">
                <span class="bond-title">
                  <HudIcon kind="title" :name="bondGroupIconKey(g.key)" :size="11" />
                  {{ g.title }}
                </span>
                <span class="bond-items">
                  <span
                    v-for="b in g.items"
                    :key="`bond-${g.key}-${b.id}`"
                    class="bond rdh-bond"
                    :class="{ banned: b.banned }"
                    :title="bondTipOf(b.id, b.name, b.banned ? 'banned' : 'usable')"
                  >
                    <span v-if="hasHudIcon('bond', b.iconId)" class="bond-disc">
                      <HudIcon
                        kind="bond"
                        :name="b.iconId"
                        :size="24"
                        :transform="bondGlyphTransform(b.id)"
                      />
                    </span>
                    <span class="bond-name">{{ b.name }}</span>
                  </span>
                </span>
              </div>
            </div>
            <p v-else class="ia-dim">盟约未读到</p>

            <p class="rdh-meta">{{ histMetaLine }}</p>
            <p v-if="histAction" class="rec-detail-note">{{ histAction }}</p>
          </div>

          <p v-if="histLoading" class="hud-empty">正在读这一局…</p>
          <p v-else-if="histError" class="hud-empty">读不了这一局：{{ histError }}</p>
          <template v-else>
            <p v-if="!recViews.length" class="hud-empty">
              这份记录没有玩家名单
            </p>
            <!-- **首领回合的伤害**（ADR-0116）：14 / 15 各一段 —— 上方是**每位玩家**的总伤害
                 （比例 × 领袖总生命），下方是游戏自己保留的**干员榜单前三**（`bossDamageList` 恒 3 条）。
                 每名干员的总输出在下面「每回合我方输出」那一段里（§8）。 -->
            <div
              v-if="bossRoundViews.length"
              class="rec-boss"
              :class="{ single: bossRoundViews.length === 1 }"
            >
              <div v-for="g in bossRoundViews" :key="`rb-${g.round}`" class="rec-boss-round">
                <p class="rec-boss-h">
                  <span class="rec-boss-h-text">
                    R{{ g.round }} · 领袖总生命 {{ g.hp > 0 ? compactStat(g.hp) : "未读到" }}
                    <template v-if="g.battleSecs">
                      · 游戏时间 {{ battleText(g.battleSecs) }}
                    </template>
                  </span>
                  <span v-if="g === bossRoundViews[0]" class="rec-boss-switch">
                    <button
                      :class="{ on: bossMetric === 'damage' }"
                      @click="bossMetric = 'damage'"
                    >
                      总伤害
                    </button>
                    <button :class="{ on: bossMetric === 'dps' }" @click="bossMetric = 'dps'">
                      DPS
                    </button>
                  </span>
                </p>
                <div class="rec-boss-top">
                  <span class="rec-boss-rank">榜单前三</span>
                  <span
                    v-for="it in g.items"
                    :key="it.key"
                    class="rec-bd-item"
                  >
                    <span class="rec-bd-face" :class="{ elite: it.golden }">
                      <img
                        v-if="it.charId && !badAvatars.has(it.charId)"
                        :src="`/avatar/${it.charId}.png`"
                        alt=""
                        loading="lazy"
                        @error="markAvatarMissing(it.charId)"
                      />
                      <span v-else>{{ unitInitial(it.name) }}</span>
                    </span>
                    <span class="rec-bd-name">{{ it.name }}<em>P{{ it.owner }}</em></span>
                    <b class="rec-bd-dmg">{{
                      bossMetric === "dps"
                        ? it.dps > 0
                          ? compactStat(it.dps)
                          : "—"
                        : compactStat(it.damage)
                    }}</b>
                    <span class="rec-bd-pct">{{ it.pct.toFixed(1) }}%</span>
                  </span>
                  <span v-if="!g.items.length" class="hud-empty">这一回合还没读到榜单</span>
                </div>
                <!-- **我方干员总输出**（ADR-0116 §8）：`BattleStats.charAdvancedStats` 是**本客户端
                     模拟到的那套阵容**（自己那 8~10 名），口径「打所有敌人」含小怪。
                     记录里只留首领回合（R14/R15）；其余回合的实时输出在实况窗「输出」卡上。
                     这张表里夹着的队友干员在记录页**不画**（ADR-0145），所以这里就是「我方」。 -->
                <div
                  v-if="bossOutputByRound.get(g.round)?.chars.length"
                  class="rec-boss-all"
                >
                  <span class="rec-boss-rank">
                    我方 {{ bossOutputByRound.get(g.round)?.chars.length }} 名 ·
                    {{
                      bossMetric === "dps"
                        ? recOutputBoss
                          ? "对领袖 DPS"
                          : "总 DPS"
                        : recOutputBoss
                          ? "对领袖"
                          : "总输出"
                    }}{{ recOutputBoss ? "" : "（含小怪）" }}
                    {{
                      bossMetric === "dps"
                        ? g.battleSecs
                          ? compactStat(
                              (bossOutputByRound.get(g.round)?.total ?? 0) / g.battleSecs,
                            )
                          : "—"
                        : compactStat(bossOutputByRound.get(g.round)?.total ?? 0)
                    }}
                  </span>
                  <span
                    v-for="c in bossOutputByRound.get(g.round)?.chars ?? []"
                    :key="`${g.round}-${c.key}`"
                    class="rec-bd-item"
                    :class="{ 'has-tip': c.dmgSlices.length > 0 }"
                    :title="c.dmgSlices.length ? undefined : c.tip"
                    :tabindex="c.dmgSlices.length ? 0 : undefined"
                    @pointerenter="showDmgTip($event, c, g.round, recOutputBoss, '占我方')"
                    @pointerleave="hideDmgTip"
                    @focus="showDmgTip($event, c, g.round, recOutputBoss, '占我方')"
                    @blur="hideDmgTip"
                  >
                    <span class="rec-bd-face">
                      <img
                        v-if="!badAvatars.has(c.charId)"
                        :src="`/avatar/${c.charId}.png`"
                        alt=""
                        loading="lazy"
                        @error="markAvatarMissing(c.charId)"
                      />
                      <span v-else>{{ unitInitial(c.name) }}</span>
                    </span>
                    <span class="rec-bd-name">
                      {{ c.name }}
                      <em v-if="c.copies > 1">×{{ c.copies }}</em>
                    </span>
                    <b class="rec-bd-dmg">{{
                      bossMetric === "dps"
                        ? c.dps > 0
                          ? compactStat(c.dps)
                          : "—"
                        : compactStat(c.damage)
                    }}</b>
                    <span class="rec-bd-pct">{{ c.pct.toFixed(1) }}%</span>
                  </span>
                </div>
              </div>
            </div>
            <!-- 结算称号（ADR-0192）：输出区下方单独一段。来源是结算名片上的 `titleList`，
                 不是本局统计推算；对不上表 / 老存档没有这一格时整段不画。 -->
            <div v-if="histTitleGroups.length" class="rec-titles">
              <p class="rec-titles-h">结算称号</p>
              <div v-for="g in histTitleGroups" :key="g.key" class="rec-title-row">
                <span class="rec-title-who">{{ g.label }}</span>
                <span class="rec-title-list">
                  <span
                    v-for="t in g.items"
                    :key="t.pic"
                    class="rec-title-chip"
                    :class="[`t-${t.type.toLowerCase()}`, `r-${t.rank}`]"
                    :title="t.tip"
                  >
                    {{ t.txt }}
                  </span>
                </span>
              </div>
            </div>
            <!-- 详情里的卡片**放进滚动容器**：一局 15 回合 × 每人十几枚棋子，展开自己那块就有
                 一两千像素高；窗口是按内容定高的，不设上限就会被夹到屏幕外、下半截看不见。
                 本局（live）不加这个上限 —— 那一块一直是这样，别顺手改掉用户看惯的高度。 -->
            <div class="rec-cards rec-cards-scroll">
            <article
              v-for="p in recViews"
              :key="p.index"
              class="rec-player"
              :class="{ me: p.self, shut: !recIsOpen(p.index), offline: p.online === false }"
            >
              <button
                class="rec-bar"
                @click="recToggle(p.index)"
              >
                <span class="rec-caret">{{ recIsOpen(p.index) ? '▾' : '▸' }}</span>
                <span class="rec-who">{{ p.title }}</span>
                <span v-if="p.self" class="rec-me">我</span>
                <!-- 掉线（用户 2026-12-01：「第 9 回合 P2 退了，P4 是一开始就退了」）：
                     掉线的人在内存里往往还留着一条托管数据，光看布阵分不出死活。 -->
                <span
                  v-if="p.online === false"
                  class="rec-offline"
                  :title="
                    p.offlineAt
                      ? `第 ${p.offlineAt} 回合起掉线`
                      : '已掉线'
                  "
                >
                  {{ p.offlineAt ? `R${p.offlineAt} 离线` : '离线' }}
                </span>
                <span class="rec-band" :class="{ dim: !p.bandName }" :title="recBandTip(p)">
                  {{ p.bandName ?? '策略未读到' }}
                </span>
                <span class="grow" />
                <!-- 血量：**最终 / 开局**（用户 2026-11-29：「开局血量放到标题栏，在最终血量那显示为
                     最终血量/开局血量」）。开局血来自策略的总生命 `bandHp`，读不到就只写最终值。 -->
                <span
                  class="rec-hp"
                  :title="p.bandHp ? `最终血量 ${p.hp} / 开局血量 ${p.bandHp}` : `最终血量 ${p.hp}（开局血未读到）`"
                >
                  ❤ {{ p.hp }}{{ p.bandHp ? `/${p.bandHp}` : '' }}
                </span>
                <!-- 「漏 N」= **整局累计**，并且**按掉血补足**（用户 2026-12-01）：
                     每漏一只扣 1 点生命、**每回合最多扣 10 点** —— 封顶那几回合超过 10 只的部分
                     详情拿不到，只能按掉血把数量补上，所以那种数后面带 `+`（= 至少这么多）。
                     自己看抓包 `337` 的自战漏，别人看联防流水。 -->
                <span
                  class="rec-leak"
                  :class="{ zero: !p.leakShown }"
                  :title="
                    `漏怪回合数 ${p.leakRounds} · 整局漏怪 ${p.leakShown}${p.leakTop ? ' 只以上' : ' 只'}` +
                    (p.self ? `\n其中自己作战 ${p.selfLeakTotal} 只；其余来自联防流水` : '')
                  "
                >
                  漏 {{ p.leakShown }}{{ p.leakTop ? '+' : '' }}
                </span>
              </button>
              <div v-show="recIsOpen(p.index)" class="rec-body">
                <p v-if="!recRowsOf(p).length" class="ia-empty sm">还没有布阵记录</p>
                <!-- 每回合一行（ADR-0092）：`R#` / 盟约（字形 + 层数）/ 商店 / 漏。
                     点一行展开布阵（干员 + 装在它身上的道具）与备战区 —— 14 回合 × 4 人平铺三行
                     太占高，收成表后一屏能看完整局。 -->
                <table v-else class="ia-table">
                  <colgroup>
                    <col class="c-r" />
                    <col />
                    <col class="c-n" />
                    <col class="c-n wide" />
                    <col class="c-n wide" />
                  </colgroup>
                  <thead>
                    <!-- 表头与单元格**同一套对齐**（用户 2026-12-06：「标题和内容要对齐一点」）：
                         回合左、盟约左、商店 / 漏 / 兜右 —— 所以 th 也挂 `c-r` / `c-n`，
                         不再靠 `th:last-child` 单独补。
                         `漏` = 漏几只(-掉血)，没掉血省略括号；`兜` = 实际兜(参与兜)（ADR-0218）。 -->
                    <tr>
                      <th class="c-r">回合</th>
                      <th>盟约</th>
                      <th class="c-n">商店</th>
                      <th class="c-n wide">漏</th>
                      <th class="c-n wide" title="实际兜(参与兜)">兜</th>
                    </tr>
                  </thead>
                  <tbody>
                    <template v-for="r in recRowsOf(p)" :key="r.round">
                      <tr class="ia-trow" :class="{ open: recOpenRound === r.round }" @click="toggleRecRound(r.round)">
                        <td
                          class="c-r"
                          :title="recSecs(r) ? `游戏时间 ${battleText(recSecs(r))}` : ''"
                        >
                          {{ r.round ? `R${r.round}` : "现在" }}
                        </td>
                        <td>
                          <span class="ia-bonds">
                            <span
                              v-if="recBandAt(p, r.round)"
                              class="ia-bandat"
                              :title="recBandAtTip(p, r.round)"
                            >⇄ {{ recBandAt(p, r.round)?.label }}</span>
                            <!-- 画出**所有有成员的盟约**（不按 `active` 过滤：人数没达标的也要画出来），
                                 数字 = 服务端 `stackCnt` 层数，没读到写 `?`，不拿人数冒充。 -->
                            <span
                              v-for="b in r.bonds"
                              :key="b.id"
                              class="ia-bond"
                              :class="{ met: b.active, unmet: !b.active }"
                              :title="recBondTip(b)"
                            >
                              <HudIcon
                                v-if="b.iconId"
                                kind="bond"
                                :name="b.iconId"
                                :size="11"
                                :transform="bondGlyphTransform(b.id)"
                              />
                              <span v-else>{{ b.name }}</span>
                              <b>{{ b.layer !== null ? b.layer : "?" }}</b>
                            </span>
                            <span v-if="!r.bonds.length" class="ia-dim">—</span>
                          </span>
                        </td>
                        <td class="c-n">{{ r.shopLv ?? "—" }}</td>
                        <td
                          class="c-n"
                          :class="{ lost: recLeakOfRound(p, r.round) > 0 || r.hpLost }"
                          :title="recLeakTip(p, r) || undefined"
                        >
                          {{ leakCellText(recLeakOfRound(p, r.round), r.hpLost) }}
                        </td>
                        <td class="c-n" :title="recCoverTip(r) || undefined">
                          {{ coverCellText(r.cover) }}
                        </td>
                      </tr>
                      <tr v-if="recOpenRound === r.round" class="ia-texp">
                        <td colspan="5">
                          <!-- **这一回合的实际出怪配置**（ADR-0154）：布阵上方的一行 ——
                               头像 + 名字 + ×N，口径与实况窗「本回合出怪」同一份排期
                               （落盘 `rounds` 按敌人合并只数）。只在历史详情里画：本局那份
                               排期已经在实况窗上有卡片，这里不重复。旧存档没有 `rounds`
                               这一格 → 写一句事实，不拿空表冒充「这回合不出怪」。 -->
                          <template v-if="r.round">
                            <div v-if="histHasSchedule" class="ia-spawn" :title="recSpawnTipOfRound(r.round)">
                              <span class="ia-spawn-h">
                                出怪<template v-if="recSpawnOfRound(r.round).length">
                                  · {{ recSpawnTotalOfRound(r.round) }} 只</template>
                              </span>
                              <span
                                v-for="e in recSpawnOfRound(r.round)"
                                :key="`spawn-${r.round}-${e.key}`"
                                class="ia-spawn-unit"
                                :title="`${nameOf(e.key)} ×${e.count}`"
                              >
                                <EnemyAvatar :id="e.key" :name="nameOf(e.key)" class="ia-spawn-face" />
                                <span class="ia-spawn-name">{{ nameOf(e.key) }}</span>
                                <b class="ia-spawn-n">×{{ e.count }}</b>
                              </span>
                              <span v-if="!recSpawnOfRound(r.round).length" class="ia-dim">
                                这一回合没记到出怪
                              </span>
                            </div>
                            <div v-else class="ia-spawn" title="旧存档没有存这一项，或这一局没读到排期">
                              <span class="ia-spawn-h">出怪</span>
                              <span class="ia-dim">没有存出怪配置</span>
                            </div>
                          </template>
                          <!-- 布阵 / 备战区：**同一套「干员块 + 装备栏」**（ADR-0107）。
                               一名干员一块：头像 32 在上、下方一排装备栏（默认 2，「大丑」6，见
                               `equipSlotsOf`），栏位按规则画满、空栏也占位 —— 一眼看出还能装几件。
                               上阵与否只看站位（`pos > 0`），道具跟着载体走，所以两排长得一样。 -->
                          <div
                            v-for="row in recLineupRows(r)"
                            :key="row.key"
                            class="ia-lineup"
                            :title="row.key === 'field' ? recChessTip(r) : undefined"
                          >
                            <span class="ia-lineup-h">{{ row.label }}</span>
                            <span
                              v-for="g in row.units"
                              :key="`${row.key}-${g.op.inst}#${g.op.id}`"
                              class="ia-slot-unit"
                            >
                              <span
                                class="ia-unit"
                                :class="{ elite: g.op.golden }"
                                :title="recChessFaceTip(g.op)"
                              >
                                <img
                                  v-if="g.op.charId && !badAvatars.has(g.op.charId)"
                                  :src="`/avatar/${g.op.charId}.png`"
                                  alt=""
                                  loading="lazy"
                                  @error="markAvatarMissing(g.op.charId)"
                                />
                                <span v-else class="ia-unit-x">{{ unitInitial(g.op.name) }}</span>
                                <b v-if="g.op.tier" class="ia-unit-tier">{{ g.op.tier }}</b>
                              </span>
                              <span class="ia-slots">
                                <span
                                  v-for="i in g.slots"
                                  :key="`slot-${i}`"
                                  class="ia-slot"
                                  :class="{ empty: !g.items[i - 1] }"
                                  :title="g.items[i - 1] ? recChessFaceTip(g.items[i - 1]) : '空装备栏'"
                                >
                                  <HudIcon
                                    v-if="g.items[i - 1]"
                                    kind="item"
                                    :name="g.items[i - 1].charId"
                                    :size="12"
                                  />
                                </span>
                              </span>
                            </span>
                            <span
                              v-for="c in row.idle"
                              :key="`${row.key}-idle-${c.id}#${c.inst}`"
                              class="ia-unit item"
                              :title="recChessFaceTip(c)"
                            >
                              <HudIcon kind="item" :name="c.charId" :size="20" />
                              <b v-if="c.tier" class="ia-unit-tier">{{ c.tier }}</b>
                            </span>
                            <span v-if="row.empty" class="ia-dim">—</span>
                          </div>
                        </td>
                      </tr>
                    </template>
                  </tbody>
                </table>
                <!-- **漏怪**（2026-12-10 合并，ADR-0157）：自己作战（抓包 `337`）与联防流水
                     合成一张表；摘要写「漏怪回合数 N · 漏 M」—— 其他玩家没有自战漏、有些
                     只拿到数量，这一行保证每个人都有可比的数（按掉血补足，见 `leakShown`）。 -->
                <div class="rec-leaks">
                  <button
                    type="button"
                    class="rec-leaks-head"
                    :aria-expanded="recSectionOpen(p.index, 'escapes')"
                    @click="recSectionToggle(p.index, 'escapes')"
                  >
                    <span class="rec-caret">{{ recSectionOpen(p.index, 'escapes') ? '▾' : '▸' }}</span>
                    <span class="rec-leaks-h">漏怪</span>
                    <span class="rec-leaks-sum">
                      漏怪回合数: {{ p.leakRounds }} · 漏 {{ p.leakShown }}{{ p.leakTop ? '+' : '' }}
                    </span>
                  </button>
                  <template v-if="recSectionOpen(p.index, 'escapes')">
                    <span
                      v-for="(e, i) in p.escaped"
                      :key="`${e.round}-${e.enemy}-${e.token ? 1 : 0}-${i}`"
                      class="rec-leak-row"
                      :title="
                        e.missing
                          ? `第 ${e.round} 回合另有 ${e.missing} 只只拿到数量（未识别）`
                          : e.enemy
                            ? `第 ${e.round} 回合漏了「${e.name}」${e.count > 1 ? ` ×${e.count}` : ''}${
                                e.bounty ? '（悬赏额外）' : e.token ? '（召唤物）' : ''
                              }`
                            : `第 ${e.round} 回合漏了${e.token ? '一个召唤物' : '一只怪'}（未识别）`
                      "
                    >
                      <span class="rec-r">R{{ e.round }}</span>
                      <template v-if="e.missing">
                        <span class="rec-leak-name">另有 {{ e.missing }} 只（未识别）</span>
                      </template>
                      <template v-else>
                        <EnemyAvatar v-if="e.enemy" :id="e.enemy" :name="e.name" class="rec-leak-face" />
                        <span class="rec-leak-name">{{
                          e.enemy ? e.name : e.token ? '召唤物（未识别）' : '（未识别敌人）'
                        }}</span>
                        <span v-if="e.count > 1" class="rec-leak-n">×{{ e.count }}</span>
                        <span v-if="e.bounty" class="rec-token rec-bounty">悬赏</span>
                        <span v-else-if="e.token" class="rec-token">召唤</span>
                      </template>
                    </span>
                  </template>
                </div>
                <!-- **一次性道具使用**（ADR-0225）：只有自己那张卡有；放在漏怪明细下方。
                     数据只记本机 323 事件；展示再按 `trapDuration === 0` 过滤成消耗型。
                     博士投影 / 拟态物质 / 信标 / 随身身份牌 带目标干员（内核已判）。 -->
                <div v-if="p.self" class="rec-leaks">
                  <button
                    type="button"
                    class="rec-leaks-head"
                    :aria-expanded="recSectionOpen(p.index, 'items')"
                    @click="recSectionToggle(p.index, 'items')"
                  >
                    <span class="rec-caret">{{ recSectionOpen(p.index, 'items') ? '▾' : '▸' }}</span>
                    <span class="rec-leaks-h">一次性道具</span>
                  </button>
                  <template v-if="recSectionOpen(p.index, 'items')">
                    <span v-if="p.itemUses === undefined" class="ia-dim">旧存档没有记录</span>
                    <span v-else-if="!p.itemUses.length" class="ia-dim">本局没有使用</span>
                    <span
                      v-for="(u, i) in p.itemUses ?? []"
                      :key="`${u.round}-${u.item}-${i}`"
                      class="rec-leak-row"
                      :title="`第 ${u.round} 回合使用「${u.name}」${u.targetName ? ` → ${u.targetName}` : ''}`"
                    >
                      <span class="rec-r">R{{ u.round }}</span>
                      <HudIcon
                        v-if="u.icon && hasHudIcon('item', u.icon)"
                        kind="item"
                        :name="u.icon"
                        :size="14"
                        class="rec-pick-face"
                      />
                      <span v-else class="rec-pick-glyph">装</span>
                      <span class="rec-leak-name">{{ u.name }}</span>
                      <span v-if="u.coinGain !== undefined" class="rec-item-gain">
                        {{ u.coinGain === null ? "金币未确认" : `+${u.coinGain} 资金` }}
                      </span>
                      <span v-if="u.targetName" class="rec-item-target">→ {{ u.targetName }}</span>
                    </span>
                  </template>
                </div>
                <!-- **商店流水**（ADR-0232）：每行是一版的整版货物（R#·#refreshSeq；装备在前）。
                     不再另列「买入」（货位上的「买」标已够）；「卖出」见下面的独立子段。
                     只有本机那张卡有；旧存档没这格 → 明说。 -->
                <div v-if="p.self" class="rec-leaks rec-shop">
                  <button
                    type="button"
                    class="rec-leaks-head"
                    :aria-expanded="recSectionOpen(p.index, 'shop')"
                    @click="recSectionToggle(p.index, 'shop')"
                  >
                    <span class="rec-caret">{{ recSectionOpen(p.index, 'shop') ? '▾' : '▸' }}</span>
                    <span class="rec-leaks-h">商店</span>
                    <span v-if="p.shop" class="rec-leaks-sum">快照 {{ p.shop.refreshes.length }}</span>
                  </button>
                  <template v-if="recSectionOpen(p.index, 'shop')">
                    <span v-if="p.shop === undefined" class="ia-dim">旧存档没有记录</span>
                    <span v-else-if="!p.shop.refreshes.length" class="ia-dim">本局没有记录</span>
                    <template v-else>
                      <span
                        v-for="s in p.shop.refreshes"
                        :key="`shop-r-${s.round}-${s.seq}`"
                        class="rec-shop-refresh"
                        :title="`第 ${s.round} 回合 · 商店序号 ${s.seq} · 商店等级 ${s.level} · 金币 ${s.coin}`"
                      >
                        <span class="rec-r rec-shop-seq">R{{ s.round }}·#{{ s.seq }}</span>
                        <span class="rec-shop-goods">
                          <span
                            v-for="g in s.goods"
                            :key="`shop-g-${s.round}-${s.seq}-${g.slot}`"
                            class="rec-shop-good"
                            :class="{ bought: g.bought }"
                            :title="`${g.name} · ${g.tier} 阶 · ${g.price} 金${g.frozen ? ' · 冻结' : ''}${g.bought ? ' · 买' : ''}`"
                          >
                            <HudIcon
                              v-if="g.item && g.charId && hasHudIcon('item', g.charId)"
                              kind="item"
                              :name="g.charId"
                              :size="14"
                            />
                            <img
                              v-else-if="!g.item && g.charId && !badAvatars.has(g.charId)"
                              :src="`/avatar/${g.charId}.png`"
                              alt=""
                              loading="lazy"
                              class="rec-leak-face"
                              @error="markAvatarMissing(g.charId)"
                            />
                            <span v-else class="rec-pick-glyph">{{ g.name.slice(0, 1) }}</span>
                            <span class="rec-shop-name">{{ g.name }}</span>
                            <b class="rec-shop-price">{{ g.price }}</b>
                            <span v-if="g.frozen" class="rec-shop-tag">冻</span>
                            <span v-if="g.bought" class="rec-shop-tag bought">买</span>
                          </span>
                          <span v-if="!s.goods.length" class="ia-dim">空</span>
                        </span>
                      </span>
                    </template>
                  </template>
                </div>
                <!-- **卖出**（ADR-0233）：原在商店块的「买入 / 卖出」小段里；买入列表删掉（货位已标「买」），
                     卖出提为独立的一节，和漏怪 / 一次性道具 / 商店一样可折叠。 -->
                <div v-if="p.self && p.shop && p.shop.sells.length" class="rec-leaks rec-sells">
                  <button
                    type="button"
                    class="rec-leaks-head"
                    :aria-expanded="recSectionOpen(p.index, 'sells')"
                    @click="recSectionToggle(p.index, 'sells')"
                  >
                    <span class="rec-caret">{{ recSectionOpen(p.index, 'sells') ? '▾' : '▸' }}</span>
                    <span class="rec-leaks-h">卖出</span>
                  </button>
                  <template v-if="recSectionOpen(p.index, 'sells')">
                    <span
                      v-for="(t, i) in p.shop.sells"
                      :key="`shop-s-${t.round}-${t.seq}-${i}`"
                      class="rec-leak-row"
                      :title="`第 ${t.round} 回合 · 卖出「${t.name}」 · 实例 ${t.inst}`"
                    >
                      <span class="rec-r rec-shop-seq">R{{ t.round }}·#{{ t.seq }}</span>
                      <img
                        v-if="!t.item && t.charId && !badAvatars.has(t.charId)"
                        :src="`/avatar/${t.charId}.png`"
                        alt=""
                        loading="lazy"
                        class="rec-leak-face"
                        @error="markAvatarMissing(t.charId)"
                      />
                      <span v-else class="rec-pick-glyph">{{ t.name.slice(0, 1) }}</span>
                      <span class="rec-leak-name">{{ t.name }}</span>
                      <span class="rec-shop-price rec-shop-plus">+{{ t.price }}</span>
                    </span>
                  </template>
                </div>
                <!-- **谁选了第几张**（用户 2026-11-27）：`playersQueue[].choice` 直接读出来的。
                     纯增益类的悬赏也只有这一段有；「谁选了哪张」这一个问题它已经答全，所以
                     2026-12-10 删掉了上面那段「因悬赏多了什么怪」（ADR-0155）。
                     R11 的混合档（装备 / 策略奖励）也落在这一段：以前只写 `allybuff_select_1`
                     这种代号（用户 2026-12-02），现在装备画客户端图标 + 名字 + 阶数，
                     策略奖励写卡名（悬停给卡面正文），ADR-0068。 -->
                <div v-if="recPicksOf(p.index).length" class="rec-leaks">
                  <span class="rec-leaks-h">机变选择</span>
                  <span
                    v-for="(k, i) in recPicksOf(p.index)"
                    :key="`pk-${k.round}-${k.unitId}-${i}`"
                    class="rec-leak-row"
                    :title="recPickTip(k)"
                  >
                    <span class="rec-r">R{{ k.round }}</span>
                    <EnemyAvatar v-if="k.enemyId" :id="k.enemyId" :name="k.name" class="rec-leak-face" />
                    <!-- 装备图标：台账里只有 70 / 116 枚有图，**缺图时退回「装」字**而不是留空
                         （`HudIcon` 查不到就什么都不画，直接用 `v-if="icon"` 会让这一行少一格） -->
                    <HudIcon
                      v-else-if="k.reward?.icon && hasHudIcon('item', k.reward.icon)"
                      kind="item"
                      :name="k.reward.icon"
                      :size="14"
                      class="rec-pick-face"
                    />
                    <span v-else-if="k.reward" class="rec-pick-glyph">{{
                      k.reward.kind === "buff" ? "策" : k.reward.kind === "choice" ? "择" : "装"
                    }}</span>
                    <span v-else class="rec-pick-noface" />
                    <!-- **显示敌人名**（用户 2026-11-28）；非悬赏档写奖励名 / 档名，查不到才写代号 -->
                    <span class="rec-leak-name">{{ k.label }}</span>
                    <span v-if="k.reward?.tier" class="rec-pick-tier">{{ k.reward.tier }} 阶</span>
                  </span>
                </div>
              </div>
            </article>
            </div>
          </template>
        </template>

      </section>
      <!-- ⑤ 内存转储（临时 · ADR-0049）：把这一拍从内存读到的东西**原样**摊成结构化文本。
           不是给玩家看的功能块，只挂在信息窗里（ADR-0091 §5 收回了 ADR-0049 的「出厂不显示」）。
           内容全是纯文本：贴问题时整段复制过去就够定位了。 -->
      <section v-if="showsHere('debug') && infoTab === 'dump' && DEV_BUILD" class="hud-debug ia-section">
        <div class="section-head">
          <span class="section-title">内存转储（临时）</span>
          <span class="grow" />
        </div>
        <!-- 工具条常驻（信息窗里也有）：这块的用途就是「看 + 复制回去贴问题」 -->
        <div class="dbg-bar">
          <span class="grow" />
          <span class="dbg-meta">{{ dbgMeta }}</span>
          <button class="chip-btn" :title="prepProbeTip" :disabled="prepProbeBusy" @click="runPrepProbe">
            {{ prepProbeBusy ? "读…" : "盟约层数" }}
          </button>
          <button class="chip-btn" :title="routeTestTip" @click="toggleTestRoute">
            {{ overlayEnemy === TEST_ROUTE_ID ? "收棋盘" : "棋盘格" }}
          </button>
          <button class="chip-btn" :title="shotTip" @click="takeShot">{{ shotLabel }}</button>
          <button class="chip-btn" :title="dbgCopyTip" @click="copyDump">{{ dbgCopied ? "已复制" : "复制" }}</button>
        </div>
        <!-- 相机（ADR-0199）：覆盖层走解析投影，这里只报「档位 / 读数年龄 / 位姿」三个输入，
             不再有「机位 自动/关/开/战」那排（相位选单应那套已随旧链路删除）。 -->
        <div class="dbg-bar">
          <span class="dbg-meta">相机</span>
          <span class="dbg-meta">{{ posTypeLabel(cameraPosType) }}</span>
          <span class="grow" />
          <span class="dbg-meta" :title="`档位 ${posTypeLabel(cameraPosType)} / 位姿读数年龄 ${cameraAge ?? '-'} ms`">{{
            cameraPose ? cameraPose.map((n) => n.toFixed(2)).join(",") : "机位未知"
          }}</span>
        </div>
        <!-- 本局战场：**图**比编号好认（游戏里不显示 mxx 这种 id）。
             内存那份（`LevelData.levelId`）与记录板遗留那份不一致时并排写出来，免得以为「内存的数一定对」。 -->
        <div v-if="battlefieldNo" class="dbg-field">
          <img v-if="battlefieldImgUrl" class="dbg-field-img" :src="battlefieldImgUrl" alt="本局战场（常规场地）" />
          <div class="dbg-field-meta">
            <b>{{ battlefieldLabel ?? `#${battlefieldNo}` }}</b>
            <span class="dbg-field-src" :title="battlefieldTip">
              {{ battlefieldFromMemory ? "内存·关卡" : "记录板·遗留" }}
            </span>
            <span v-if="battlefieldOcrNo && battlefieldOcrNo !== battlefieldNo" class="dbg-field-warn">
              记录板 #{{ battlefieldOcrNo }}
            </span>
          </div>
        </div>
        <pre ref="dbgPre" class="dbg-text">{{ debugText }}</pre>
        <!-- 盟约层数探针（ADR-0047 §3.3）：服务端那份 prep 条目里的 stackCnt 才是真层数 -->
        <pre v-if="prepProbeText" class="dbg-text dbg-probe">{{ prepProbeText }}</pre>
      </section>
      </div>

      <!-- ⑥ 敌人详情（点小图标 / 点 Boss 进来）：HUD 只有 360 宽，所以是一张自己的小卡，
           不是图鉴里那张 640 宽的情报卡（那张在这里会溢出、也读不完） -->
      <div v-if="detail" class="detail-mask" @click.self="detailId = null">
        <div class="detail-card">
          <header class="detail-head">
            <EnemyAvatar :id="detail.id" :name="nameOf(detail.id)" class="detail-avatar" />
            <div class="detail-title">
              <strong>{{ nameOf(detail.id) }}</strong>
              <span class="detail-sub">
                {{ detail.index }}
                <span v-if="detailIsBoss && runBossHidden" class="detail-tag">{{ HIDDEN_BOSS_LABEL }}</span>
              </span>
            </div>
            <button class="chip-btn" @click="detailId = null">{{ IS_LIVE ? "✕" : "‹ 敌人图鉴" }}</button>
          </header>
          <!-- 图鉴卡（ADR-0088）：级别页签 = 图鉴原值；从当回合敌人进来时多一个「回合 N」页签
               （同一张表、四维换成该回合加成后的值），默认就停在这一页；图鉴入口没有这一页。 -->
          <EnemySheet
            :enemy="detail"
            :races="enemyFile?.races ?? {}"
            :constants="constants"
            :round="detailFrom === 'card' ? run.round : null"
            :scale="detailFrom === 'card' ? roundScale : null"
            :blood="detailFrom === 'card' ? bossBloodOf(detail.id) : null"
            :override="detailFrom === 'card' ? overrideAt(detail.id, run.round) : null"
            :garrison="garrisonOf(detail.id)"
            @select="(id) => openDetail(id, 'dex')"
          />

          <!-- 详情卡下方：**被点那个敌人**自己的路线（用户 2026-11-21：「只有飞行敌人要路线图」
               「点了那个敌人就显示该敌人的所有路线，每个路线分开，并且可以切换显示/隐藏」）。
               选了战场且标定过 → 叠在 910×512 的实机底图上；否则退回网格。
               **非飞行敌人整块不渲染**（连标题一起，用户 2026-11-21：「其他敌人本回合路线这一块
               直接去掉」）；飞行敌人这一块会出现 —— 图 / 网格照样画，没线时写一行原因。 -->
          <section v-if="detailRouteVisible" class="detail-routes">
            <div class="route-head">
              <span>本回合路线</span>
              <span class="route-stage">
                回合 {{ run.round }} · 关卡 {{ stageLabel || "—" }}
                <template v-if="isBossRound(run.round)">（首领关）</template>
                <template v-if="shownField"> · {{ battlefieldEntry?.label ?? "" }} · {{ shownField?.kind }}</template>
              </span>
              <span class="grow" />
              <span v-if="!shownField" class="route-tag">虚线 = 飞行</span>
            </div>
            <p v-if="run.bossId && roundBossId && roundBossId !== run.bossId" class="route-warn">
              这张图属于 {{ bossLabel(roundBossId) }}，不是本局首领 {{ bossLabel(run.bossId) }}
            </p>

            <!-- 为什么这里没有路线图（地面敌人 / 这类槽位本回合没排 / 首领没出场 / 机动未知）：
                 一行说明，不留白。 -->
            <p v-if="detailRouteNote" class="route-empty">{{ detailRouteNote }}</p>

            <!-- 实机底图：**铺满整张卡**（用户 2026-11-21：「路线实机地图太小了，占满 hud 窗口宽度」
                 —— 之前按网格宽度 144px 显示，路线挤在中间看不清）。
                 **只要标定过就画**，不管这一回合有没有那条线：图是战场参考（用户 2026-11-22：
                 「飞行敌人显示实际图，用我标定的数据」），绑在「有没有路线」上会让整张图凭空消失。
                 没标定 → 退回下面的网格。 -->
            <div
              v-if="stageReady"
              class="stage-wrap"
              :style="{ aspectRatio: `${STAGE_W} / ${STAGE_H}` }"
            >
              <img class="stage-img" :src="shownField?.url" alt="实机战场" />
              <svg class="stage-svg" :viewBox="`0 0 ${STAGE_W} ${STAGE_H}`">
                <template v-if="visibleRoutes.length">
                  <!-- 先给所有可见路线铺一层深色描边：实机图很亮（雪地），细虚线在上面几乎看不见 -->
                  <template v-for="rt in visibleRoutes" :key="'h' + rt.key">
                    <polyline
                      v-for="s in rt.strokes"
                      :key="s.key"
                      :points="stagePts(s.points)"
                      fill="none"
                      stroke="#0b0d12"
                      stroke-opacity="0.55"
                      stroke-width="5"
                      :stroke-dasharray="rt.motion === 'FLY' ? '4 3' : undefined"
                      stroke-linejoin="round"
                      stroke-linecap="round"
                    />
                  </template>
                  <template v-for="rt in visibleRoutes" :key="rt.key">
                    <polyline
                      v-for="s in rt.strokes"
                      :key="s.key"
                      :points="stagePts(s.points)"
                      fill="none"
                      :stroke="rt.color"
                      stroke-width="2.4"
                      :stroke-dasharray="rt.motion === 'FLY' ? '4 3' : undefined"
                      stroke-linejoin="round"
                      stroke-linecap="round"
                    />
                    <!-- 一步都不走的路线（首领）：标一枚点，说明它站在这儿 -->
                    <circle
                      v-for="(m, i) in rt.markers"
                      :key="'m' + i"
                      :cx="cellPt(m).x"
                      :cy="cellPt(m).y"
                      r="5"
                      :fill="rt.color"
                      stroke="#0b0d12"
                      stroke-width="2"
                    />
                  </template>
                </template>
              </svg>
            </div>

            <p v-if="shownField && !stageReady" class="route-empty">
              这张场地未标定
            </p>
            <!-- 首领关（14/15）没有可用的实机底图：最终领袖场地那张只框到半张棋盘，标不出来。
                 说清楚「为什么这里只有网格」。 -->
            <p v-if="!shownField && isBossRound(run.round) && detailRoutes.length" class="route-empty">
              首领关 · 网格地图
            </p>

            <!-- 未选战场 / 没标定 / 首领关（14/15）的网格画法：同样不要求「有路线」 -->
            <svg
              v-if="!stageReady && roundLevel"
              class="route-map"
              :viewBox="`0 0 ${boardW} ${boardH}`"
              :width="boardW"
              :height="boardH"
            >
              <rect width="100%" height="100%" fill="#0b0c0e" />
              <g v-for="(row, r) in roundLevel.map" :key="r">
                <rect
                  v-for="(cellIdx, c) in row"
                  :key="c"
                  :x="c * CELL_SIZE"
                  :y="r * CELL_SIZE"
                  :width="CELL_SIZE"
                  :height="CELL_SIZE"
                  :fill="tileColor(roundLevel, cellIdx)"
                  stroke="#000"
                  stroke-opacity="0.25"
                  stroke-width="1"
                />
              </g>
              <text
                v-for="(p, i) in startCells"
                :key="'s' + i"
                :x="p.col * CELL_SIZE + CELL_SIZE / 2"
                :y="p.row * CELL_SIZE + CELL_SIZE / 2 + 3"
                class="door"
                text-anchor="middle"
              >出</text>
              <text
                v-for="(p, i) in endCells"
                :key="'e' + i"
                :x="p.col * CELL_SIZE + CELL_SIZE / 2"
                :y="p.row * CELL_SIZE + CELL_SIZE / 2 + 3"
                class="door end"
                text-anchor="middle"
              >守</text>
              <template v-for="rt in visibleRoutes" :key="'h' + rt.key">
                <polyline
                  v-for="s in rt.strokes"
                  :key="s.key"
                  :points="gridPts(s.points)"
                  fill="none"
                  stroke="#0b0d12"
                  stroke-opacity="0.6"
                  stroke-width="4.5"
                  :stroke-dasharray="rt.motion === 'FLY' ? '3 2.4' : undefined"
                  stroke-linejoin="round"
                  stroke-linecap="round"
                />
              </template>
              <template v-for="rt in visibleRoutes" :key="rt.key">
                <polyline
                  v-for="s in rt.strokes"
                  :key="s.key"
                  :points="gridPts(s.points)"
                  fill="none"
                  :stroke="rt.color"
                  stroke-width="2"
                  :stroke-dasharray="rt.motion === 'FLY' ? '3 2.4' : undefined"
                  stroke-linejoin="round"
                  stroke-linecap="round"
                />
                <circle
                  v-for="(m, i) in rt.markers"
                  :key="'m' + i"
                  :cx="cellPt(m).x"
                  :cy="cellPt(m).y"
                  r="5"
                  :fill="rt.color"
                  stroke="#0b0d12"
                  stroke-width="2"
                />
              </template>
            </svg>
            <p v-if="!shownField && !battlefieldNo && detailRoutes.length" class="route-empty">
              本局战场未认出
            </p>
            <!-- 一条路线一行：点一下切显隐（用户 2026-11-21：「每个路线分开，并且可以切换显示/隐藏」）。
                 藏起来的那行仍然留着（暗掉），否则藏了就点不回来了。 -->
            <ul v-if="detailRoutes.length" class="route-legend">
              <li v-for="rt in detailRoutes" :key="rt.key">
                <button
                  class="route-toggle"
                  :class="{ off: isRouteHidden(rt.key) }"
                  :title="routeToggleTitle(rt)"
                  @click="toggleRoute(rt.key)"
                >
                  <span class="swatch" :style="{ background: isRouteHidden(rt.key) ? '#3a4152' : rt.color }" />
                  <span class="route-label">{{ rt.label }}</span>
                  <span class="route-n">{{ rt.sub }} · {{ routeLenText(rt) }}</span>
                  <span class="route-eye">{{ isRouteHidden(rt.key) ? "显示" : "隐藏" }}</span>
                </button>
              </li>
            </ul>
          </section>
        </div>
      </div>
    </template>

    <!-- 伤害统计的图表悬停（ADR-0220 / ADR-0221）：记录页与实况输出卡共用；
         原生 title 画不了图 → fixed 卡，pointer-events:none，窗口内夹紧。 -->
    <div
      v-if="dmgTip"
      ref="dmgTipEl"
      class="dmg-tip"
      :class="{ ready: dmgTip.ready }"
      :style="{ left: `${dmgTip.left}px`, top: `${dmgTip.top}px` }"
    >
      <div class="rdt-head">
        <span class="rdt-name">{{ dmgTip.row.name }}</span>
        <span class="rdt-spacer" />
        <span class="rdt-pill">R{{ dmgTip.round }}</span>
        <span class="rdt-pill mode">{{ dmgTip.boss ? "对领袖" : "总输出" }}</span>
      </div>

      <div class="rdt-stat-grid">
        <div>
          <div class="rdt-label">{{ dmgTip.boss ? "对领袖" : "总输出" }}</div>
          <div class="rdt-big">
            {{ Math.round(dmgTip.row.damage).toLocaleString("en-US") }}
          </div>
        </div>
        <div class="rdt-side">
          <span>{{ dmgTip.shareLabel }} <b>{{ dmgTip.row.pct.toFixed(1) }}%</b></span>
          <span>
            DPS
            <b>{{
              dmgTip.row.dps > 0
                ? Math.round(dmgTip.row.dps).toLocaleString("en-US")
                : "—"
            }}</b>
            <template v-if="dmgTip.row.secs > 0">
              · 游戏时间 <b>{{ battleText(dmgTip.row.secs) }}</b>
            </template>
          </span>
          <span class="rdt-peak">单次最高 <b>{{ dmgPeakText(dmgTip.row.maxHit) }}</b></span>
        </div>
      </div>

      <div class="rdt-divider" />

      <div class="rdt-chart-head">
        <span class="rdt-chart-title">伤害构成</span>
        <span class="rdt-source">{{ dmgTip.boss ? "客户端总输出" : "总输出" }}</span>
      </div>
      <div class="rdt-bars">
        <div
          v-for="s in dmgTip.row.dmgSlices"
          :key="s.type"
          class="rdt-bar"
          :class="`t${s.type}`"
        >
          <div class="rdt-bar-head">
            <span class="rdt-bar-name"><span class="rdt-dot" />{{ s.name }}</span>
            <span class="rdt-bar-value">
              <b>{{ Math.round(s.value).toLocaleString("en-US") }}</b>
              <em>{{ s.pct.toFixed(1) }}%</em>
            </span>
          </div>
          <div class="rdt-track"><span :style="{ width: `${s.pct}%` }" /></div>
        </div>
      </div>
      <div class="rdt-source-note">
        打所有敌人 · 构成合计
        {{ Math.round(dmgTip.row.dmgTotal).toLocaleString("en-US") }}
      </div>
      <p v-for="n in dmgTip.row.notes" :key="n" class="rdt-note">{{ n }}</p>
    </div>

    <!-- ④ 设置浮窗（用户 2026-12-09：「设置页不要单独一个 tab，搞个浮窗」）：齿轮点开、
         点卡外或右上 ✕ 收起，再点齿轮也收起。**挂在加载状态之外** —— 齿轮在应用栏里始终可点，
         数据还没落 / 加载失败时它也得能开（页里放哪几项待定，现在只有一句空态）。 -->
    <div v-if="settingsOpen" class="set-mask" @click.self="settingsOpen = false">
      <div class="set-card" role="dialog" aria-label="设置">
        <header class="set-head">
          <b>设置</b>
          <button class="set-x" title="收起" @click="settingsOpen = false">✕</button>
        </header>
        <div class="set-group">
          <div class="set-group-head">
            <p class="set-group-h">实况窗外观</p>
            <button class="set-reset" title="恢复实况窗外观默认值" @click="resetLiveAppearance">
              恢复默认
            </button>
          </div>
          <div class="set-font-head">
            <span>字体分级</span>
            <span>字号</span>
            <span>文字透明度</span>
            <span>颜色</span>
          </div>
          <div v-for="t in liveFontRows" :key="t.id" class="set-font-row">
            <span class="set-font-tier">
              <b>{{ t.label }}</b>
              <small>{{ t.range }}</small>
            </span>
            <div class="set-font-ctl">
              <input
                class="set-range"
                type="range"
                :min="LIVE_FONT_SCALE_MIN * 100"
                :max="LIVE_FONT_SCALE_MAX * 100"
                step="1"
                :value="t.scale"
                :title="`${t.label}字号倍率`"
                @input="setLiveFontScale(t.id, $event)"
              />
              <span class="set-font-val">{{ t.scale }}%</span>
            </div>
            <div class="set-font-ctl">
              <input
                class="set-range"
                type="range"
                min="0"
                max="100"
                step="1"
                :value="t.opacity"
                :title="`${t.label}文字透明度`"
                @input="setLiveTextOpacity(t.id, $event)"
              />
              <span class="set-font-val">{{ t.opacity }}%</span>
            </div>
            <span class="set-font-color">
              <label
                class="set-font-pick"
                :title="t.colorTitle"
              >
                <input
                  class="set-color-input"
                  type="color"
                  :value="t.colorPick"
                  @input="setLiveTextColor(t.id, $event)"
                  @change="setLiveTextColor(t.id, $event)"
                />
                <span
                  class="set-font-swatch"
                  :style="t.colorStyle"
                />
              </label>
              <button
                v-if="t.color"
                class="set-font-orig"
                title="恢复原配色"
                @click="setLiveTextColor(t.id, null)"
              >
                ↺
              </button>
            </span>
          </div>
          <div class="set-hr" />
          <p class="set-sub-h">卡片</p>
          <div class="set-row">
            <span class="set-k">卡片底色</span>
            <span class="grow" />
            <label class="set-color" :class="{ off: !liveLookUsesCardFill }">
              <input
                class="set-color-input"
                type="color"
                :value="liveLook.cardColor"
                :disabled="!liveLookUsesCardFill"
                title="卡片底色"
                @input="setLiveCardColor"
                @change="setLiveCardColor"
              />
              <span class="set-color-chip" :style="{ background: liveLook.cardColor }" />
              <span class="set-color-hex">{{ liveLook.cardColor.toUpperCase() }}</span>
            </label>
          </div>
          <div class="set-row">
            <span class="set-k">底色不透明度</span>
            <input
              class="set-range"
              type="range"
              min="0"
              max="100"
              step="1"
              :value="Math.round(liveLook.cardOpacity * 100)"
              :disabled="!liveLookUsesCardFill"
              title="卡片底色不透明度"
              @input="setLiveCardOpacity"
            />
            <b class="set-v">{{ Math.round(liveLook.cardOpacity * 100) }}%</b>
          </div>
          <div class="set-row">
            <span class="set-k">卡片显示方式</span>
            <span class="grow" />
            <span class="set-seg">
              <button
                v-for="s in LIVE_CARD_STYLES"
                :key="s.id"
                class="set-seg-btn"
                :class="{ on: liveLook.cardStyle === s.id }"
                :aria-pressed="liveLook.cardStyle === s.id"
                @click="setLiveCardStyle(s.id)"
              >
                {{ s.label }}
              </button>
            </span>
          </div>
          <p class="set-sub-h">盟约</p>
          <div class="set-row">
            <span class="set-k">盟约间隔</span>
            <input
              class="set-range"
              type="range"
              :min="LIVE_BOND_GAP_MIN"
              :max="LIVE_BOND_GAP_MAX"
              step="1"
              :value="liveLook.bondGap"
              title="盟约图标的横向 / 纵向间隔"
              @input="setLiveBondGap"
            />
            <b class="set-v">{{ Math.round(liveLook.bondGap) }}px</b>
          </div>
        </div>
        <div class="set-group">
          <p class="set-group-h">实况窗卡片</p>
          <div class="set-row">
            <span class="set-k">卡片宽度</span>
            <input
              class="set-range"
              type="range"
              :min="LIVE_WIDTH_MIN"
              :max="LIVE_WIDTH_MAX"
              step="10"
              :value="liveWidthSetting"
              title="实况窗的窗口宽度，卡片随窗口铺满"
              @input="setLiveWidth"
              @change="setLiveWidth"
            />
            <b class="set-v">{{ liveWidthSetting }}px</b>
          </div>
          <div v-for="c in LIVE_CARDS" :key="c.id" class="set-row">
            <span class="set-k">{{ c.title }}</span>
            <span class="grow" />
            <label class="set-tgl">
              <input
                type="checkbox"
                :checked="liveCardOn(c.id)"
                :disabled="liveCardOn(c.id) && liveCardsOnCount <= 1"
                title="至少留一张卡片"
                @change="toggleLiveCard(c.id)"
              />
              显示
            </label>
            <label class="set-tgl">
              <input
                type="checkbox"
                :checked="liveCardFoldedDefault(c.id)"
                @change="toggleLiveCardFolded(c.id)"
              />
              默认折叠
            </label>
          </div>
        </div>

        <div class="set-group">
          <p class="set-group-h">信息窗</p>
          <div class="set-row">
            <span class="set-k">退出按钮</span>
            <span class="grow" />
            <span class="set-seg">
              <button
                class="set-seg-btn"
                :class="{ on: infoExitConfirm }"
                :aria-pressed="infoExitConfirm"
                title="点退出按钮后再确认一次才退出 HUD"
                @click="setInfoExitConfirm(true)"
              >
                二次确认
              </button>
              <button
                class="set-seg-btn"
                :class="{ on: !infoExitConfirm }"
                :aria-pressed="!infoExitConfirm"
                title="点退出按钮直接退出 HUD"
                @click="setInfoExitConfirm(false)"
              >
                直接退出
              </button>
            </span>
          </div>
        </div>

        <div class="set-group">
          <p class="set-group-h">对局记录</p>
          <div class="set-row">
            <span class="set-k">我方输出</span>
            <span class="grow" />
            <label class="set-tgl">
              <input
                type="checkbox"
                :checked="config.recordOutputTotal === true"
                title="默认只显示对领袖伤害（上行逐击）；勾上则显示客户端统计的总输出（含小怪）"
                @change="toggleRecordOutput"
              />
              含小怪
            </label>
          </div>
        </div>

        <div class="set-group">
          <p class="set-group-h">OBS 浏览器源</p>
          <div class="set-row">
            <span class="set-k">直播源</span>
            <span class="grow" />
            <label class="set-tgl">
              <input
                type="checkbox"
                :checked="config.obsEnabled === true"
                :disabled="obsBusy"
                title="只监听 127.0.0.1，只读"
                @change="toggleObsEnabled"
              />
              启用
            </label>
          </div>
          <div class="set-row">
            <span class="set-k">端口</span>
            <input
              class="set-num"
              type="number"
              :min="OBS_PORT_MIN"
              :max="OBS_PORT_MAX"
              :value="config.obsPort ?? OBS_PORT_DEFAULT"
              :disabled="obsBusy"
              title="换端口后立即重新监听"
              @change="setObsPort"
            />
            <span class="grow" />
            <span class="set-v">{{ obsStateShort }}</span>
          </div>
          <div class="set-row">
            <span class="set-k">地址</span>
            <span class="set-url" :title="obsUrl">{{ obsUrl }}</span>
            <button class="set-copy" title="复制地址" @click="copyObsUrl">
              {{ obsCopied ? "已复制" : "复制" }}
            </button>
          </div>
          <p v-if="obsNotice" class="set-note">{{ obsNotice }}</p>
        </div>

        <div class="set-group">
          <p class="set-group-h">热键</p>
          <div class="set-row">
            <span class="set-k">显示 / 隐藏</span>
            <span class="grow" />
            <span v-if="hotkeyStatus && !hotkeyStatus.toggle" class="set-warn">被占用</span>
            <button
              class="set-key"
              :class="{ on: hotkeyCapturing === 'toggle' }"
              title="点一下，再按新的组合键；Esc 取消"
              @click="startHotkeyCapture('toggle')"
            >
              {{ hotkeyCapturing === "toggle" ? "录制中…" : hotkeys.toggle.text }}
            </button>
          </div>
          <div class="set-row">
            <span class="set-k">截图</span>
            <span class="grow" />
            <span v-if="hotkeyStatus && !hotkeyStatus.shot" class="set-warn">被占用</span>
            <button
              class="set-key"
              :class="{ on: hotkeyCapturing === 'shot' }"
              title="点一下，再按新的组合键；Esc 取消"
              @click="startHotkeyCapture('shot')"
            >
              {{ hotkeyCapturing === "shot" ? "录制中…" : hotkeys.shot.text }}
            </button>
          </div>
        </div>

        <div class="set-group">
          <p class="set-group-h">棋子默认档位</p>
          <div class="set-row">
            <span class="set-k">按我的养成初始化</span>
            <span class="grow" />
            <button
              class="set-key"
              :class="{ on: chessInitBusy }"
              :disabled="chessInitBusy"
              title="读玩家 box 的精英化 / 等级，写入棋子图鉴的额外加成档位"
              @click="initChessBonusFromBox"
            >
              {{ chessInitBusy ? "读取中…" : "初始化" }}
            </button>
          </div>
          <p v-if="chessInitMsg" class="set-note">{{ chessInitMsg }}</p>
        </div>

        <p class="set-foot">
          <span>版本 {{ appVersion || "—" }}</span>
          <span
            v-if="dataVersion"
            :class="{ warn: seasonMismatch }"
            :title="seasonMismatch ? `数据包 ${seasonExpected} / 这一局 ${seasonSeen}\n${live?.season?.detail ?? ''}` : ''"
          >
            数据包 {{ dataVersion }}<template v-if="seasonMismatch"> · 这一局 {{ seasonSeen || "?" }}</template>
          </span>
        </p>
      </div>
    </div>

    <!-- 信息窗退出按钮的二次确认（ADR-0235）：默认点 ✕ 只开这张卡，卡里的「退出」才真的 close_hud。
         盖住整窗（含应用栏），z-index 50 高过设置浮窗 46；取消 / 点卡外 / Esc 都只收卡。 -->
    <div v-if="exitConfirmOpen" class="exit-mask" @click.self="cancelExitHud">
      <div class="exit-card" role="alertdialog" aria-modal="true" aria-label="退出确认">
        <p class="exit-title">退出 HUD？</p>
        <div class="exit-actions">
          <button class="exit-btn" autofocus @click="cancelExitHud">取消</button>
          <button class="exit-btn danger" @click="confirmExitHud">确认退出</button>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
/* 视觉口径 = 明日方舟（用户 2026-11-22：「hud 的 ui 风格能不能改的更有明日方舟风格一点」）。
   方舟的界面语言就四条，这份样式是它们的直接兑现：
     1. **近黑底 + 米白字 + 琥珀金**。金只给「当前 / 可操作 / 数值」，不当装饰铺；
     2. **直角**（圆角一律 0），关键块用右下切角（`clip-path`）—— 方舟卡片的手势；
     3. **细线分层**（1px、低对比）+ 留白，不靠色块切分；
     4. **字距**：小字拉开发（0.06~0.1em），数字等宽（`tabular-nums`），标题加粗不加大。
   色值全走 `--ak-*` 变量：`scripts/verify_hud.mjs` 会断言旧的那套蓝灰（`#4a6d9e` /
   `#6d9bd1` / `#2f4a72`）一个都不剩 —— 那是「游戏设置面板」的颜色，不是方舟的。 */
.hud {
  width: 100%;
  /* 高度**按内容**（不再铺满窗口）：真窗口的高度就是这么量出来交给 Rust 的
     （`ResizeObserver` → `resize_hud`）。铺满的话内容变矮时窗口永远缩不回去。 */
  height: auto;
  box-sizing: border-box;
  padding: 8px 9px 9px;
  display: flex;
  flex-direction: column;
  gap: 8px;
  /* 方舟色板。放在骨架**之后**：先看怎么排、再看染什么颜色；而且 `verify_hud` 那条
     「根元素不是 `height: 100%`」要在 `.hud {` 后 300 字符内读到 `height: auto`。 */
  --ak-bg: rgba(11, 12, 14, 0.9);
  --ak-bg-2: rgba(26, 27, 30, 0.92);
  --ak-line: rgba(234, 230, 218, 0.16);
  --ak-line-2: rgba(234, 230, 218, 0.3);
  --ak-text: #eae6da;
  --ak-dim: #8d8a80;
  --ak-dim-2: #625f58;
  --ak-gold: #f2b62e;
  --ak-gold-hi: #ffd75e;
  --ak-gold-dim: rgba(242, 182, 46, 0.45);
  --ak-red: #d9503f;
  --ak-green: #6fa87a;
  /* 底：一层极淡的 135° 斜纹 + 一层自上而下的黑。斜纹是方舟面板的「材质」，
     直接用 background 叠，不额外占一层（否则半透明的纹会压在文字上，字会发灰）。
     实况窗不用这一层：它整窗透明（ADR-0094，用户 2026-12-06「窗口背景改成透明」），
     只有每块自己的半透明底 —— 见下面 `.hud.live` 的覆盖。 */
  background:
    repeating-linear-gradient(135deg, rgba(255, 255, 255, 0.016) 0 1px, transparent 1px 6px),
    linear-gradient(180deg, rgba(24, 25, 28, 0.94), rgba(7, 8, 10, 0.95));
  border: 1px solid var(--ak-line);
  border-radius: 0;
  color: var(--ak-text);
  font-family: "Microsoft YaHei UI", "Microsoft YaHei", "微软雅黑", "PingFang SC", sans-serif;
  font-size: 12px;
  line-height: 1.4;
  overflow: hidden;
  user-select: none;
  /* 详情卡是 `position: fixed` 的窗口级遮罩，锚点是窗口不是这里；这里只为 `::after` 定位 */
  position: relative;
}
/* 左上角一小段金线 = 方舟每块面板都有的「定位角」（`z-index` 压在详情遮罩下面） */
.hud::after {
  content: "";
  position: absolute;
  left: 0;
  top: 0;
  width: 2px;
  height: 26px;
  background: var(--ak-gold);
  pointer-events: none;
  z-index: 5;
}
/* 实况窗没有底板了（ADR-0094），浮着的角标跟着去掉 */
.hud.live::after {
  display: none;
}
/* 自检下拉打开时给窗口留出竖直空间：面板是 `position: fixed`（要逃开上面的 `overflow: hidden`），
   不参与内容高度，窗口矮的时候（加载失败那一屏只有几十像素）会被窗口边缘切掉。
   `:has()` 是 WebView2 的 Chromium 基线（105+，2022 起），这里只用来「撑一下窗口」。
   **只对实况窗**：它是按内容定高的；信息窗本身就是滚动容器，撑高反而会顶出窗口。 */
.hud.live:has(.panel) {
  min-height: 380px;
}
/* 实况窗：**整窗透明**（ADR-0094，用户 2026-12-06）—— 没有底板、没有描边、没有斜纹，
   只剩每块内容自己的半透明底，游戏画面从缝里透出来。窗口本身还是 360 宽（版式不变）。 */
.hud.live {
  background: transparent;
  border: 0;
}
/* 信息窗（ADR-0091 §5）：普通可缩放窗口 —— 根元素铺满窗口、自己当滚动容器，正文比窗口高就滚。
   头部 sticky 钉在顶上（实况窗反过来：高度跟内容，所以它是 `height: auto`，见上面 `.hud`）。 */
.hud.info {
  height: 100%;
  overflow: hidden;
}
/* ⚠ flex 列里的子项默认会被压扁：内容一多，`overflow` 就不滚而是把每块挤成一条。 */
.hud.info > * {
  flex: 0 0 auto;
}
/* 正文是唯一会滚的那一格；`scrollbar-gutter: stable` 让它在「有 / 没滚动条」之间不重排 */
.hud.info > .ia-body {
  flex: 1 1 auto;
  min-height: 0;
  overflow-y: auto;
  overflow-x: hidden;
  scrollbar-gutter: stable;
}
/* 实况窗里这层只是包了一下悬赏块，不能变成一个盒子（否则跟其余块的 8px gap 断掉） */
.hud.live .ia-body {
  display: contents;
}
/* 信息窗自己的滚动条：中性细条（全局那条是 12px 浅灰，属于方舟面板那一套） */
.hud.info > .ia-body::-webkit-scrollbar {
  width: 10px;
  height: 10px;
}
.hud.info > .ia-body::-webkit-scrollbar-track {
  background: transparent;
}
.hud.info > .ia-body::-webkit-scrollbar-thumb {
  background: #2f3640;
  border: 3px solid transparent;
  background-clip: content-box;
  border-radius: 999px;
}
.hud.info > .ia-body::-webkit-scrollbar-thumb:hover {
  background: #3d4652;
  background-clip: content-box;
}
/* 信息窗自己就是滚动容器：里面这几块**不再各带一个固定高度的滚动区** —— 否则窗口一拉高就
   出现「框里滚 + 框外滚」两层滚动条（原来那 520 上限是给按内容定高的浮窗用的）。 */
.hud.info .dbg-text,
.hud.info .dbg-probe,
.hud.info .rec-cards-scroll {
  max-height: none;
}
.hud-loading,
.hud-error,
.hud-empty {
  margin: 0;
  color: var(--ak-dim);
  font-size: 11px;
  letter-spacing: 0.04em;
}
/* 数字 / 机位档位那一排小按钮（内存转储的「机位」用；原组件菜单的宽度三档已随 ADR-0091 删除） */
.pm-seg {
  display: inline-flex;
  gap: 4px;
  flex: none;
}
.pm-seg .chip-btn {
  padding: 2px 6px;
  font-variant-numeric: tabular-nums;
}
.hud-error {
  color: var(--ak-red);
}

/* 拖动柄 = 首卡块头（`.st-bh.is-drag`，见下面「实况窗的信息块」那一段）；加载中 / 失败那一屏
   还没有卡片，那一行文字临时兼任拖动柄 —— 两处都给 `move` 光标提示。 */
.hud-loading,
.hud-error {
  cursor: move;
}
.grow {
  flex: 1;
}
.chip-btn {
  display: inline-flex;
  align-items: center;
  flex: none;
  gap: 3px;
  background: transparent;
  color: var(--ak-dim);
  border: 1px solid var(--ak-line);
  border-radius: 0;
  padding: 2px 7px;
  font-family: inherit;
  font-size: 11px;
  letter-spacing: 0.06em;
  cursor: pointer;
  transition:
    border-color 0.12s,
    color 0.12s,
    background 0.12s;
}
.chip-btn:hover:not(:disabled) {
  border-color: var(--ak-gold);
  color: var(--ak-gold);
}

.chip-btn.on {
  background: rgba(242, 182, 46, 0.14);
  border-color: var(--ak-gold);
  color: var(--ak-gold-hi);
}
.chip-btn.close {
  padding: 2px 5px;
}
.chip-btn.close:hover {
  background: rgba(217, 80, 63, 0.16);
  border-color: var(--ak-red);
  color: #ff9d8f;
}
/* 破坏性操作的按钮（删一份对局记录）：平时跟别的 chip 一样淡，悬停 / 已上膛才转红 */
.chip-btn.danger:hover:not(:disabled),
.chip-btn.danger.arming {
  border-color: #7a2a2a;
  color: #e06666;
}
/* 地图（只在详情卡里画）：出 / 守格与路线 */
.route-map {
  width: 100%;
  height: auto;
  max-height: 200px;
  background: #0b0c0e;
  border: 1px solid var(--ak-line);
  border-radius: 0;
}
.door {
  font-size: 7px;
  font-weight: 700;
  letter-spacing: 0.04em;
  fill: var(--ak-gold-hi);
  paint-order: stroke;
  stroke: #0b0c0e;
  stroke-width: 1.6px;
  pointer-events: none;
}
.door.end {
  fill: #7ec8d8;
}

/* 区块标题（回合计数 / 敌人信息共用）：一条金竖线 + 小字，和「主要盟约 / 附加盟约」同一种手势 */
.section-head {
  width: 100%;
  display: flex;
  align-items: center;
  gap: 6px;
}
.section-title {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  padding-left: 5px;
  border-left: 1px solid var(--ak-gold-dim);
  color: var(--ak-dim);
  font-size: 10.5px;
  letter-spacing: 0.1em;
}
/* 标题那两枚字形是白掩码：抬成暗金，才认得出是「记账 / 敌人」的记号 */
.section-title :deep(.hud-ico) {
  color: var(--ak-gold-dim);
}
.section-meta {
  color: var(--ak-dim-2);
  font-size: 9.5px;
  letter-spacing: 0.04em;
  font-variant-numeric: tabular-nums;
}

/* 内存转储（临时 · ADR-0049）：一整段等宽文本，**可选中复制**。
   没有任何排版野心 —— 它的价值在于「原样」，所以不换行、不省略：
   横向超出就让这段文本自己横滚（挤进 360 宽反而读不出结构）。 */
.hud-debug {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-height: 0;
}
.hud-debug .dbg-bar {
  display: flex;
  align-items: center;
  gap: 6px;
  margin: 0;
  font-size: 10px;
  line-height: 1.4;
  color: var(--ak-dim-2);
}
.hud-debug .dbg-meta {
  font-variant-numeric: tabular-nums;
  color: var(--ak-dim);
}
.hud-debug /* 本局战场底图（内存转储区）：宽度铺满这块、高度按比例，旁边一行写清来源 */
.dbg-field {
  display: flex;
  flex-direction: column;
  gap: 3px;
  margin: 0 0 4px;
}
.dbg-field-img {
  width: 100%;
  height: auto;
  display: block;
  border: 1px solid var(--ak-gold-dim);
}
.dbg-field-meta {
  display: flex;
  align-items: baseline;
  gap: 6px;
  font-size: 10.5px;
  color: var(--ak-dim);
}
.dbg-field-meta b {
  color: var(--ak-text);
  font-size: 11.5px;
}
.dbg-field-warn {
  color: var(--ak-gold-hi);
}
.dbg-text {
  margin: 0;
  padding: 6px 7px;
  /* 上限给按内容定高的实况窗用（面板里那截不可控的文本）；信息窗里被 `.hud.info .dbg-text` 放开 */
  max-height: 520px;
  overflow: auto;
  background: rgba(0, 0, 0, 0.28);
  color: var(--ak-text);
  font-family: ui-monospace, "Cascadia Mono", Consolas, monospace;
  font-size: 10px;
  line-height: 1.35;
  white-space: pre;
  tab-size: 2;
  user-select: text;
  cursor: text;
}
.hud-debug .dbg-text::-webkit-scrollbar {
  width: 6px;
  height: 6px;
}
/* 探针结果（ADR-0047 §3.3）：和主转储分开一块，点一次「盟约层数」才长出来 */
.dbg-probe {
  margin-top: 6px;
  max-height: 300px;
  border-top: 1px solid rgba(242, 182, 46, 0.35);
  color: var(--ak-gold);
}

/* ══ 实况窗的信息块（ADR-0095，用户 2026-12-06：「C 符合需求，但有点丑」）══════
   三张薄卡 + 一块盟约卡，统一「2px 金线 + 9px 大写字距」的块头；
   数字 13/700 + tabular、分母 9；四维 2×2 小格；已完成计数整格压到 50%。
   窗口本身仍然整窗透明（ADR-0094），卡只是很薄的一层底。 */
.st-block {
  background: rgba(10, 11, 13, 0.62);
  border: 1px solid rgba(234, 230, 218, 0.1);
  border-radius: 6px;
  padding: 6px 8px 7px;
}
/* 块头：后四张是折叠按钮（用户 2026-12-06：整条可点，右侧一枚 ▾ / ▸）；
   首张被**拖动柄**征用了，折叠让给它右边那枚 `.st-fold`（ADR-0098）。 */
.st-bh {
  display: flex;
  align-items: center;
  gap: 5px;
  width: 100%;
  margin: 0 0 6px;
  padding: 0;
  border: 0;
  background: transparent;
  color: inherit;
  font: inherit;
  text-align: left;
  cursor: pointer;
}
.st-bh:hover b {
  color: var(--ak-text);
}
/* 折叠后块头不再留下面那 6px（否则空卡多一条边距） */
.st-bh.shut {
  margin-bottom: 0;
}
/* 首卡块头兼作窗口拖动柄（ADR-0098）：整条可拖，抓取面积靠上下各 3px padding 撑，
   再用等量负 margin 抵掉 —— 块头文本的位置与卡片高度都不动。 */
.st-bh.is-drag {
  padding: 3px 0;
  margin: -3px 0 3px;
  cursor: move;
}
.st-bh.is-drag.shut {
  margin-bottom: 0;
}
.st-bh::before {
  content: "";
  width: 2px;
  height: 10px;
  flex: none;
  background: var(--ak-gold-dim);
}
.st-bh b {
  font-size: 9px;
  font-weight: 600;
  letter-spacing: 0.18em;
  color: var(--ak-dim-2);
}
/* 右侧「统计 + 箭头」一组：统计在左、箭头贴最右 */
.st-bh-end {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  margin-left: auto;
  min-width: 0;
}
.st-bh i {
  font-style: normal;
  font-size: 9px;
  color: var(--ak-dim-2);
  font-variant-numeric: tabular-nums;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.st-chev {
  flex: none;
  width: 0;
  height: 0;
  border-left: 4px solid transparent;
  border-right: 4px solid transparent;
  border-top: 5px solid var(--ak-dim-2);
  transition: transform 0.12s;
}
/* 折起来时箭头朝右（▸），展开时朝下（▾） */
.st-bh.shut .st-chev {
  transform: rotate(-90deg);
}
/* 首卡那枚折叠按钮：16×14 的透明方块，免得 4px 的箭头太难点中（`.st-chev` 本来只有 8×5）。
   负 margin 把多出来的宽度收回卡片内边距，右侧对齐全卡其他块头。 */
.st-fold {
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 16px;
  height: 14px;
  margin: -3px -3px -3px 0;
  padding: 0;
  border: 0;
  background: transparent;
  cursor: pointer;
}
.st-fold:hover .st-chev {
  border-top-color: var(--ak-gold);
}
.st-fold:focus-visible {
  outline: 1px solid var(--ak-gold-dim);
  outline-offset: 1px;
}
/* 块头里的两档切换（实况窗盟约卡：可用 / 禁用，ADR-0168）：两枚小按钮拼一段，
   选中的那半描金（与信息窗「总伤害 / DPS」那组同一套配色）。 */
.st-seg {
  display: inline-flex;
  flex: none;
  gap: 2px;
}
.st-seg-btn {
  padding: 0 4px;
  border: 1px solid transparent;
  border-radius: 3px;
  background: transparent;
  color: var(--ak-dim-2);
  font: inherit;
  font-size: 8.5px;
  line-height: 1.5;
  letter-spacing: 0.04em;
  cursor: pointer;
}
.st-seg-btn.on {
  color: #d8b071;
  border-color: rgba(216, 176, 113, 0.55);
  background: rgba(120, 90, 40, 0.25);
}
.st-seg-btn:hover:not(.on) {
  color: var(--ak-text);
}

/* 出现回合：图标在左，名称右上、计数右下（用户 2026-12-06：「还是原来那种形式」）。
   四项按内容宽排，不铺满整行 —— 4 列 `1fr` 会把间距拉得很散。 */
.count-strip {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 2px 12px;
}
.count-item {
  display: flex;
  align-items: center;
  gap: 5px;
  min-width: 0;
  padding: 2px 4px;
  border: 0;
  border-radius: 4px;
}
.count-item :deep(.hud-ico) {
  opacity: 0.92;
}
/* 本回合这一类：暗金底 + 1px 金边（换回合只换颜色，尺寸不动） */
.count-item.now {
  background: rgba(242, 182, 46, 0.1);
  box-shadow: inset 0 0 0 1px var(--ak-gold-dim);
}
/* 已完成的那一类：只压暗**图标与计数**，名称保持正文白 ——
   整格 `opacity: 0.5` 曾把这几个特训名压得看不清（用户 2026-12-09：「颜色太淡了」，ADR-0140）。 */
.count-item.done :deep(.hud-ico),
.count-item.done .count-num {
  opacity: 0.55;
}
.count-text {
  display: flex;
  flex-direction: column;
  gap: 0;
  min-width: 0;
  line-height: 1.15;
}
.count-num {
  color: var(--ak-text);
  font-size: 12.5px;
  font-weight: 700;
  line-height: 1.1;
  font-variant-numeric: tabular-nums;
}
.count-num s {
  text-decoration: none;
  font-size: 9px;
  font-weight: 500;
  color: var(--ak-dim);
}
/* 名称用正文白（不是 `--ak-dim-2`）：这张表里就这三个字是「是哪一类」的答案，
   压到暗灰之后在游戏画面上根本读不出（用户 2026-12-09，ADR-0140）。 */
.count-name {
  max-width: 100%;
  margin: 0;
  overflow: hidden;
  color: var(--ak-text);
  font-size: 9.5px;
  white-space: nowrap;
  text-overflow: ellipsis;
}

/* 本局首领：上排「头像 38 + 名字 + 副标」，下排四维（宽的时候自动铺四列） */
.st-bosses {
  display: flex;
  gap: 6px;
}
.st-boss {
  display: flex;
  flex-direction: column;
  gap: 0;
  flex: 1 1 0;
  min-width: 0;
  padding: 4px;
  border: 1px solid var(--ak-line);
  border-radius: 4px;
  background: rgba(255, 255, 255, 0.02);
  color: var(--ak-text);
  text-align: left;
  cursor: pointer;
}
.st-boss-top {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
}
.st-boss:hover {
  border-color: var(--ak-gold-dim);
}
.st-boss.is-mine {
  border-color: var(--ak-gold-dim);
}
.st-boss.is-hidden {
  border-color: rgba(78, 200, 196, 0.34);
}
.st-boss.is-hidden:hover {
  border-color: rgba(78, 200, 196, 0.6);
}
.st-boss-face {
  width: 38px;
  height: 38px;
  flex: none;
  object-fit: contain;
  border-radius: 3px;
  background: #0b0c0e;
}
/* 没数据时那块位置写一个问号，卡片尺寸不跳 */
.st-boss-none {
  display: grid;
  place-items: center;
  border: 1px dashed var(--ak-line);
  color: var(--ak-dim-2);
  font-size: 14px;
}
.st-boss-text {
  display: flex;
  flex-direction: column;
  gap: 1px;
  min-width: 0;
}
.st-boss-name {
  overflow: hidden;
  font-size: 11px;
  font-weight: 600;
  white-space: nowrap;
  text-overflow: ellipsis;
}
.st-boss-meta {
  font-size: 9px;
  color: var(--ak-dim-2);
}
/* 首领那张卡上的四维：和出怪卡同一套小格，宽度够就一行四列 */
.st-boss-stats {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(62px, 1fr));
  gap: 0 6px;
  margin-top: 4px;
  padding-top: 4px;
  border-top: 1px solid rgba(255, 255, 255, 0.07);
}
/* 隐藏回合（R15）两张首领并排时，每张卡只剩 ~129px 内宽 —— `auto-fit` 的 62px 下限只容得下一列，
   四维会摊成竖着四行。这里钉死两列（四个格子 = 两行），单卡那一路仍按宽度自动铺四列
   （用户 2026-12-09：「首领两列布局时，四维改为两行显示」，ADR-0140）。 */
.st-bosses.two .st-boss-stats {
  grid-template-columns: repeat(2, minmax(0, 1fr));
}

/* 本回合出怪：**两列，一种一行两张**（用户 2026-12-11：「特训敌人不要一种占一行了，统一一行两张」）。
   以前特训 / 首领走「大卡」那一档、跨整行，一回合 4~6 种时看板被拉高一截；现在所有卡同尺寸，
   四维统一 2×2 —— 详情、路线按钮、排序（特训 → 首领 → 精英 → 普通）都没动（ADR-0169）。 */
.st-cards {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 5px;
}
.st-card {
  display: block;
  min-width: 0;
  padding: 4px 5px 5px;
  border: 1px solid var(--ak-line);
  border-radius: 4px;
  background: rgba(255, 255, 255, 0.025);
  color: var(--ak-text);
  text-align: left;
  cursor: pointer;
}
.st-card:hover {
  border-color: var(--ak-gold-dim);
}
.st-top {
  display: flex;
  align-items: center;
  gap: 5px;
  min-width: 0;
}
.st-face {
  width: 28px;
  height: 28px;
  flex: none;
  object-fit: contain;
  border-radius: 3px;
  background: #0b0c0e;
}
.st-title {
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  gap: 1px;
  min-width: 0;
}
.st-name {
  overflow: hidden;
  font-size: 10px;
  line-height: 1.2;
  white-space: nowrap;
  text-overflow: ellipsis;
}
.st-meta {
  overflow: hidden;
  color: var(--ak-text);
  font-size: 8px;
  white-space: nowrap;
  text-overflow: ellipsis;
}
/* 关卡 / 模式覆盖过白值（ADR-0205）：卡面上那枚「覆盖」小标 ——
   金框小字，和 `×N` 同一行；悬停写清覆盖了哪一格、来自哪个关卡 */
.st-ov {
  flex: none;
  align-self: center;
  padding: 0 2px;
  border: 1px solid rgba(242, 182, 46, 0.55);
  color: var(--ak-gold);
  font-size: 8px;
  line-height: 1.4;
  white-space: nowrap;
}
/* 卡上的 ×N（公式算不出来时 `.live` 退回内存实测，颜色压暗） */
.st-count {
  flex: none;
  color: var(--ak-gold-hi);
  font-size: 12px;
  font-weight: 700;
  font-variant-numeric: tabular-nums;
}
.st-count.live {
  color: var(--ak-dim-2);
}
.st-count-diff {
  flex: none;
  color: #cf9a5a;
  font-size: 9px;
}
/* 四维：一律 2×2（标签 8.5 灰 / 数字 10 粗）—— 所有卡同宽，不再有「大卡铺四列」那一档 */
.st-stats {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 0 6px;
  margin-top: 4px;
  padding-top: 4px;
  border-top: 1px solid rgba(255, 255, 255, 0.07);
}
.st-stat {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: 3px;
  min-width: 0;
  line-height: 1.6;
}
.st-stat .k {
  color: var(--ak-dim-2);
  font-size: 8.5px;
}
.st-stat .v {
  color: var(--ak-text);
  font-size: 10px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
}
/* 飞行怪的「路线」：压到 8.5px 的小 chip，不跟 ×N 抢位置 */
.st-route {
  flex: none;
  padding: 1px 3px;
  border: 1px solid var(--ak-line);
  border-radius: 3px;
  background: transparent;
  color: var(--ak-dim);
  font-size: 8.5px;
  letter-spacing: 0.06em;
  cursor: pointer;
}
.st-route:hover {
  color: var(--ak-gold);
  border-color: var(--ak-gold-dim);
}
.st-route.on {
  color: var(--ak-gold);
  border-color: var(--ak-gold);
  background: rgba(200, 168, 96, 0.12);
}
/* 卡与卡之间 7px 的缝：游戏画面从缝里透出来，看得出是「浮着」而不是「盖住」 */
.hud-status {
  display: flex;
  flex-direction: column;
  gap: 7px;
}
/* 选择器：这一回合是哪类（点一格弹出来；改 / 清空都在这儿） */
/* 敌人信息：类型 / 首领那排卡片（看板 = 只看不改，记账在回合计数表里）
   内容居中：这一排卡片只剩「图标 + 短名」一行，卡片又比内容宽（`min-width` + 被拉齐到
   首领卡两行的高度），靠左上会各自留一块空角。 */
.type-row {
  width: 100%;
  display: flex;
  flex-wrap: wrap;
  gap: 3px;
}
.type-row .type {
  align-items: center;
  justify-content: center;
}

/* 敌人 */
.hud-enemies {
  display: flex;
  flex-wrap: wrap;
  gap: 3px;
}
/* 棋子图鉴：标题行 + 筛选行 + 头像网格（ADR-0089） */
.hud-chess {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

/* 输出（ADR-0116 §8 / ADR-0176）：一张卡两截 —— 上「对领袖·榜单前三」、下「我方每名干员」，
   结构与游戏领袖战右侧那块「伤害排行」同一套行（名次 / 头像 / 名字 / 伤害 / 百分比），
   两截共用一个 总伤害 / DPS 切换。 */
.hud-output {
  display: flex;
  flex-direction: column;
  gap: 5px;
}
.bd-rows {
  display: flex;
  flex-direction: column;
  gap: 2px;
}
/* 两截的分段小标题（ADR-0176）：`对领袖 · 榜单前三` / `我方 N 名 · 合计 …` */
.bd-sub {
  margin: 4px 0 1px;
  color: var(--ak-dim-2);
  font-size: 9px;
  font-weight: 600;
  letter-spacing: 0.02em;
}
/* 输出卡两档视图切换（ADR-0161 / 0179）：**按钮在块头**（`st-seg-btn`），正文不再占一行；
   游戏时长也不上屏（DPS 的分母只在悬停里说明）。 */
.bd-row {
  display: flex;
  align-items: center;
  gap: 5px;
  padding: 1px 0;
  font-size: 10.5px;
  color: var(--ak-text);
  font-variant-numeric: tabular-nums;
}
.bd-rank {
  flex: none;
  width: 10px;
  text-align: right;
  font-size: 9px;
  color: var(--ak-dim-2);
}
.bd-row.top .bd-rank {
  color: var(--ak-gold);
  font-weight: 700;
}
.bd-face {
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 18px;
  height: 18px;
  overflow: hidden;
  border-radius: 4px;
  background: rgba(255, 255, 255, 0.06);
  font-size: 9px;
  color: var(--ak-dim);
}
.bd-face img {
  display: block;
  width: 100%;
  height: 100%;
  object-fit: cover;
}
.bd-face.elite {
  box-shadow: inset 0 0 0 1px var(--ak-gold-dim);
}
.bd-name {
  flex: 1 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.bd-name em {
  margin-left: 3px;
  font-style: normal;
  font-size: 8.5px;
  color: var(--ak-dim-2);
}
.bd-row.self .bd-name {
  color: var(--ak-gold-hi);
}
.bd-dmg {
  flex: none;
  font-size: 10.5px;
  font-weight: 700;
}
.bd-pct {
  flex: none;
  width: 38px;
  text-align: right;
  font-size: 9.5px;
  color: var(--ak-dim-2);
}
.bd-row.top .bd-pct {
  color: var(--ak-gold);
}

/* 悬赏候选（ADR-0040）：**自己一块**（用户 2026-11-23：「悬赏信息单独一块，不要放到敌人信息里」）。
   一行 = 一张卡（金币 / 怪名 + 卡型·场次·路线 / 机动）；不做成卡片，因为这里是**比价**用的清单 ——
   六行竖着排，金币和场次才能一眼扫完。ADR-0095 起这块也套同一套薄卡 + 块头。 */
.hud-bounty {
  display: flex;
  flex-direction: column;
  gap: 5px;
  padding: 6px 8px 7px;
  background: rgba(10, 11, 13, 0.62);
  border: 1px solid rgba(234, 230, 218, 0.1);
  border-radius: 6px;
}
/* 两段的分隔小字（ADR-0057）：「本回合（内存）」与「可选（抓包）」来源不同，别让人以为是同一份
   东西的两种状态。只占一行 9.5px，不抢卡片的地方。 */
.bounty-group {
  margin: 2px 0 0;
  font-size: 9.5px;
  line-height: 1.3;
  color: var(--ak-dim-2);
  letter-spacing: 0.04em;
}
/* 本回合那几只：整张卡描一圈暖金 —— 「马上要打的」和「屏上可选、还没选」一眼分开 */
.bounty-card.now {
  border-color: rgba(196, 158, 84, 0.55);
}
/* 自己选的那张（R3 选完挂到 R4）：候选整组收起之后还留在板上，描一圈暗金作区分 */
.bounty-card.mine {
  border-color: var(--ak-gold-dim);
}
/* 六张卡：**两列**（用户 2026-12-06）。三列时卡里得同时让步（名字两行、只数角标、四维一行一格），
   让步之后卡面更挤；两列和上面「本回合出怪」的 `.st-cards` 同宽，卡内也是同一套 `.st-*`。 */
.bounty-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 5px;
}
/* 一张卡：**就是出怪卡那张卡**（`.st-card`）。整张可点 → 打开敌人详情卡（飞行敌人那里看路线）。 */
.bounty-card {
  display: block;
  min-width: 0;
  padding: 4px 5px 5px;
  background: rgba(255, 255, 255, 0.025);
  border: 1px solid var(--ak-line);
  border-radius: 4px;
  color: var(--ak-text);
  text-align: left;
  cursor: pointer;
  transition: border-color 0.12s;
}
.bounty-card:hover {
  border-color: var(--ak-gold-dim);
}
/* 非悬赏档（R11 的装备 / 策略奖励，ADR-0068）：图标画在出怪卡的头像位（28），没有图的写一个字 */
.bounty-glyph {
  display: flex;
  align-items: center;
  justify-content: center;
  color: #d8b071;
  font-size: 13px;
  font-weight: 700;
}
/* 这些卡不是敌人，点不开详情：别给手型，免得让人以为能点 */
.bounty-card.other {
  cursor: default;
}
.bounty-card.other:hover {
  border-color: var(--ak-line);
}
/* 右下角切角的直角卡片 —— 方舟的卡片手势。`clip-path` 会连边框一起裁掉斜口，
   所以切角那边没有描边线，这正是方舟那种「缺一角」的样子。 */
.type {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 1px;
  padding: 3px 4px 4px;
  min-width: 62px;
  background: linear-gradient(180deg, rgba(38, 39, 43, 0.92), rgba(20, 21, 24, 0.92));
  border: 1px solid var(--ak-line);
  border-radius: 0;
  color: var(--ak-text);
  cursor: pointer;
  position: relative;
  clip-path: polygon(0 0, 100% 0, 100% calc(100% - 7px), calc(100% - 7px) 100%, 0 100%);
  transition:
    border-color 0.12s,
    background 0.12s;
}
/* 左上角一小条金：方舟卡片上的「条目」记号（不可点的块也有，属于版式不属于交互） */
.type::before {
  content: "";
  position: absolute;
  left: 0;
  top: 0;
  width: 2px;
  height: 9px;
  background: var(--ak-gold-dim);
}
.type:hover {
  border-color: var(--ak-line-2);
}
/* 类型块的第一行 = 客户端图标 + 短名（图标是原色图，不用染色） */
/* 「首领」那一枚 chip（敌人图鉴那一排的最右边）：图标是客户端那只首领标记，
   展开态与类型 chip 一致；隐藏首领换成青色那只。 */
.type.boss.open {
  border-color: var(--ak-gold);
  background: rgba(242, 182, 46, 0.14);
  color: var(--ak-gold-hi);
}
.type-line {
  display: inline-flex;
  align-items: center;
  gap: 4px;
}
.type-name {
  font-size: 12px;
  font-weight: 600;
  letter-spacing: 0.04em;
}
.type-count {
  font-size: 10px;
  color: var(--ak-dim);
  letter-spacing: 0.06em;
  font-variant-numeric: tabular-nums;
}
/* 展开着的类型：金边，一眼看出「下面那排图标是哪一类的」 */
.type.open {
  border-color: var(--ak-gold);
  background: linear-gradient(180deg, rgba(62, 49, 20, 0.6), rgba(26, 23, 16, 0.92));
}
.type.open .type-count {
  color: var(--ak-gold-hi);
}
/* 隐秘核心（隐藏首领）：暗金，和普通首领一眼分开 */
.type-count.hiding {
  color: var(--ak-gold);
}
.detail-tag {
  margin-left: 4px;
  padding: 0 4px;
  border: 1px solid var(--ak-gold-dim);
  border-radius: 0;
  background: transparent;
  color: var(--ak-gold);
  font-size: 9px;
  letter-spacing: 0.08em;
}
/* 「首领」那一枚 chip（敌人图鉴那一排的最右边）：金色描边 = 它不是一个**特训类型**，
   而是「本局首领 / 隐藏首领」那一摊。2026-11-24 起它**可以点**（以前是看板里的静态标记）。 */
.type.boss {
  cursor: pointer;
  border-color: rgba(242, 182, 46, 0.4);
  background: linear-gradient(180deg, rgba(64, 50, 20, 0.55), rgba(24, 21, 16, 0.92));
}
/* 特异：固定的第 4 个计数器，用虚线边区分 */
.type.fixed {
  border-style: dashed;
  border-color: rgba(234, 230, 218, 0.22);
}

/* 盟约：一张薄卡（ADR-0095），**组内还是原来那套**（用户 2026-12-06：「盟约图标和文本的
   显示还是用之前的设置」）—— 30px 圆盘 + 9 列网格 + 名字在盘下面。 */
.hud-bonds {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 6px 8px 7px;
  background: rgba(10, 11, 13, 0.62);
  border: 1px solid rgba(234, 230, 218, 0.1);
  border-radius: 6px;
}
/* 一组盟约 = 标题一行 + 徽章网格一行 */
.bond-row {
  display: flex;
  flex-direction: column;
  gap: 2px;
}
/* 分组名用一条金色竖线钉住：方舟的分组就是「一根线 + 一组条目」 */
.bond-title {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  flex: none;
  align-self: flex-start;
  padding-left: 5px;
  border-left: 1px solid var(--ak-gold-dim);
  color: var(--ak-dim-2);
  font-size: 10px;
  line-height: 1.35;
  letter-spacing: 0.1em;
}
/* 分组标题那两枚字形（旗 / 星）是掩码，默认 `currentColor` 会跟着 `--ak-dim-2` 一起暗掉：
   抬到暗金，才认得出是「常驻 / 临时盟约」的两枚记号 */
.bond-title :deep(.hud-ico) {
  color: var(--ak-gold-dim);
}
/* 列数跟着窗口宽自动排（336 宽下 8 列、360 下 9 列），不再写死 9 列 + 一个 330px 断点 */
.bond-items {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(32px, 1fr));
  gap: 3px;
}
.bond {
  display: flex;
  flex-direction: column;
  align-items: center;
  /* 没字形的盟约（乌萨斯 / 聚合…）没有盘，文字靠底对齐，和旁边那格的下沿齐平 */
  justify-content: flex-end;
  gap: 1px;
  min-width: 24px;
  padding: 0;
  background: transparent;
  border: none;
  color: var(--ak-text);
  font-size: 8px;
  line-height: 1.2;
  letter-spacing: 0;
  text-align: center;
  /* 每个格子只有 30~35px：4 字的名字（34px）刚好放得下，再多就会连成一片，所以必须 nowrap */
  white-space: nowrap;
}
/* 盟约圆盘（实机那种）：**四段同心**，按 9× 放大 + 半径标尺逐像素量出来的（不是凭感觉画）。
   口径来源：客户端 UI 包序列化字段（`skin_colorize` 驱动发光与选中框、字形白掩码平涂、
   `m_Material=0` 无自定义 shader）+ 1920×1080 本局页实测 + 盘素材 `bond_icon_bg`(71×71) 的
   径向剖面，详见 `docs/research/盟约图标渲染定案.md` §4.5/§4.6。

   径向剖面（盘半径 R，中位数，1px 环带）：
     0.5R~0.75R  填充（可用 #0EDDA8 / 不可用 #2C403B），一直亮到 ~78%R
     0.85R~1.0R  **贴边的那一圈**：可用是压暗（#12A083 → #1A8E71，这就是「内圈阴影」），
                 不可用反而是提亮（#394341 → #565C5B，这就是「外圈浅白环」）
     1.0R 之外   外辉光（可用偏薄荷、不可用几乎无）

   ⚠️ 三个踩过的坑：
     1. 环必须**贴边**（85%~100%R）。放到 70% 就成了盘中间一道暗箍，跟实机完全不是一回事。
     2. `radial-gradient(circle)` 默认按 farthest-corner 取 100%（30px 方框 = 21.2px），
        而盘半径只有 15px —— 不写 `closest-side` 环会被推到裁剪线外，变成一圈硬白边。
     3. 亮环别用 1px 硬描边：实机是渐隐段，缩到 30px 时硬边会变成白线。

   字形颜色**两态是反的**：亮盘配近黑深绿（#012011），暗盘配浅色（#CACCCC）。
   做成「禁用=压暗+深字」会立刻不对 —— 实机是「换暗底盘 + 浅字 + 浅环」。
   ⚠️ HUD 现在只画**可用态**（禁用盟约由抓包 / 内存给，根本不出现在看板上）：下面只保留了亮盘那份。
   2026-12-06：盘从 30px 收到 16px、改成「名字左侧一枚小盘」—— 当天用户又要求改回原来的
   30px 圆盘 + 9 列网格（「盟约图标和文本的显示还是用之前的设置」），所以尺寸与排布都回到原样。 */
.bond-disc {
  --disc-fill: #0edda8;
  --disc-fade: rgba(14, 221, 168, 0.5);
  --disc-glow: rgba(26, 200, 155, 0.42);
  --bond-glyph: #012011;
  position: relative;
  display: grid;
  place-items: center;
  width: 26px;
  height: 26px;
  flex: none;
  border-radius: 50%;
  /* 可用态：实机是**白盘染色**（素材 `1_1` 是 55×55 纯白盘，只有 alpha 形状），
     边缘那段"变暗"其实是 alpha 渐隐（半透明薄荷压在暗底上），不是画上去的暗环 ——
     所以这里只做填充 + 渐隐，别加环。 */
  background: radial-gradient(
    circle closest-side at 50% 50%,
    var(--disc-fill) 0 76%,
    var(--disc-fade) 90%,
    transparent 100%
  );
  box-shadow: 0 0 5px 0 var(--disc-glow);
}
/* 亮盘上必须用**深色字形**（实机就是近黑的深绿，不是纯黑） */
.bond-disc :deep(.hud-ico.mask) {
  background-color: var(--bond-glyph);
}
/* 禁用盟约（ADR-0168；2026-12-11 用户要在实况窗盟约卡里也能切到「禁用」那一半）：
   与研究里那套**不可用盘**同源 —— 暗青 `#2c403b` + 贴边浅环 `#565c5b` + 浅字 `#cacccc`，
   名字一起压暗。口径与历史详情头 `.rdh-bonds .bond.banned` 一致，两处不再各调一套色。 */
.hud-bonds .bond.banned {
  color: var(--ak-dim-2);
}
.hud-bonds .bond.banned .bond-disc {
  --disc-fill: #2c403b;
  --disc-edge: #3f4a47;
  --disc-rim: #565c5b;
  --disc-glow: rgba(86, 93, 91, 0.18);
  --bond-glyph: #cacccc;
  background: radial-gradient(
    circle closest-side at 50% 50%,
    var(--disc-fill) 0 74%,
    var(--disc-edge) 84%,
    var(--disc-rim) 93%,
    transparent 100%
  );
}

/* 滚动条也换成方舟的：细、金、直角 */
.hud :deep(::-webkit-scrollbar) {
  width: 8px;
  height: 8px;
}
.hud :deep(::-webkit-scrollbar-track) {
  background: transparent;
}
.hud :deep(::-webkit-scrollbar-thumb) {
  background: var(--ak-gold-dim);
  border-radius: 0;
}
.hud :deep(::-webkit-scrollbar-thumb:hover) {
  background: var(--ak-gold);
}
/* 敌人图鉴：展开 = **平铺头像网格**（用户 2026-11-24：「就是助手中敌人页那样」）——
   格子只有头像 + 左上角图鉴编号，flex-wrap 铺开；点一下开详情卡。 */
.dex-body {
  padding: 2px 0 0;
}
.dex-grid {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
}
.dex-tile {
  position: relative;
  width: 52px;
  height: 52px;
  padding: 0;
  background: var(--ak-bg-2);
  border: 1px solid var(--ak-line);
  border-radius: 0;
  overflow: hidden;
  cursor: pointer;
}
.dex-tile:hover {
  border-color: var(--ak-gold);
}
.dex-face {
  display: block;
  width: 100%;
  height: 100%;
  object-fit: cover;
}
.dex-index {
  position: absolute;
  top: 0;
  left: 0;
  padding: 1px 3px;
  background: rgba(0, 0, 0, 0.72);
  color: var(--ak-gold-hi);
  font-size: 8px;
  line-height: 1.1;
  font-variant-numeric: tabular-nums;
}
/* 首领那一格：分「最终领袖 / 隐秘核心 · 最终领袖」两组，各自一片平铺网格；
   本局抽到的那两只（`HudRun.bossId` / `SceneGameData.hiddenBossId`）描金边 + 右下角「本局」。 */
.dex-group + .dex-group {
  margin-top: 5px;
}
.dex-group-head {
  display: flex;
  align-items: baseline;
  gap: 4px;
  padding: 0 0 2px 1px;
  color: var(--ak-gold);
  font-size: 9px;
  letter-spacing: 0.06em;
}
.dex-group-count {
  color: var(--ak-dim-2);
  font-variant-numeric: tabular-nums;
}
.dex-tile.mine {
  border-color: var(--ak-gold);
}
.dex-mine {
  position: absolute;
  right: 0;
  bottom: 0;
  padding: 0 3px;
  background: rgba(242, 182, 46, 0.9);
  color: #1b160b;
  font-size: 8px;
  font-weight: 700;
  line-height: 1.3;
  letter-spacing: 0.04em;
}
/* 敌人详情（HUD 自己那张小卡） */
/* 遮罩按**窗口**（`fixed`）而不是按看板（`absolute`）：详情卡比看板高得多，
   锚在看板上的话它会被压成一个小滚动区（`max-height: 100%` 量的是看板高度）。
   窗口高度由 `syncHeight` 按卡的自然高度报给 Rust。 */
.detail-mask {
  position: fixed;
  inset: 0;
  background: rgba(4, 5, 6, 0.8);
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 10px;
  z-index: 10;
}
.detail-card {
  width: 100%;
  max-height: 100%;
  overflow-y: auto;
  background: linear-gradient(180deg, rgba(24, 25, 28, 0.98), rgba(9, 10, 12, 0.98));
  border: 1px solid var(--ak-line-2);
  /* 顶部一道金：方舟的面板标题条 */
  border-top: 2px solid var(--ak-gold);
  border-radius: 0;
  padding: 9px;
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.detail-head {
  display: flex;
  align-items: center;
  gap: 7px;
}
.detail-avatar {
  width: 40px;
  height: 40px;
  object-fit: contain;
  flex: none;
  border: 1px solid var(--ak-line);
  background: #0b0c0e;
}
.detail-title {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
}
.detail-title strong {
  font-size: 13px;
  font-weight: 700;
  letter-spacing: 0.06em;
}
.detail-sub {
  font-size: 10px;
  color: var(--ak-dim-2);
  letter-spacing: 0.04em;
  word-break: break-all;
}
.hud-actions {
  display: flex;
  gap: 4px;
  margin-top: auto;
  padding-top: 6px;
  border-top: 1px solid var(--ak-line);
}

/* ══════════════════════════════════════════════════════════════════════════
   实况窗的详情页 = 图鉴里那一页（ADR-0104）

   用户 2026-12-06：「详情的样式和图鉴中的对齐，配色不用。」两块都是同一个 `EnemySheet`
   （顶部信息框 / 能力 / 级别页签 + 12 项数值 / 天赋技能 / 相关敌人），样式本来就该一模一样 ——
   所以这里**不覆盖卡内部**：小标题、页签、四维表、原始参数全部沿用图鉴那一套。

   只做两件事：
     ① 遮罩里那张卡得有个底（图鉴那边是整页、没有壳）—— 圆角 6 + 发丝边 + 深底，
        不再有原来那道通栏 2px 金条；
     ② 头部尺寸对齐图鉴页：头像 44、副标题 11px、右上那枚 chip 24px。
   配色不追图鉴的浅色壳（用户：「配色不用」）：遮罩卡是深底，游戏画面还透一点。
   ══════════════════════════════════════════════════════════════════════════ */
.hud.live .detail-mask {
  background: rgba(6, 7, 9, 0.74);
}
/* 去掉顶部那道 2px 通栏金条：图鉴那一页没有壳，也就没有这条线 */
.hud.live .detail-card {
  padding: 10px 10px 12px;
  border: 1px solid rgba(234, 230, 218, 0.1);
  border-top-width: 1px;
  border-top-color: rgba(234, 230, 218, 0.1);
  border-radius: 6px;
  background: rgba(12, 13, 16, 0.97);
}
/* 与信息窗那一页同尺寸（`.hud.info .detail-*`） */
.hud.live .detail-avatar {
  width: 44px;
  height: 44px;
}
.hud.live .detail-sub {
  font-size: 11px;
}
.hud.live .detail-mask .chip-btn {
  height: 24px;
  border-radius: 3px;
}
/* 详情卡下方那组路线（原来的「地图」面板已下线，搬到这儿） */
.detail-routes {
  display: flex;
  flex-direction: column;
  gap: 4px;
  border-top: 1px solid var(--ak-line);
  padding-top: 7px;
}
.route-head {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
  font-size: 11px;
  color: var(--ak-text);
}
/* 标题与按钮占第一行；「回合 / 关卡 / 战场 / 场地」整行折到第二行，挤不着按钮 */
.route-head > span:first-child,
.route-head > .chip-btn {
  flex: none;
  white-space: nowrap;
}
.route-head > span:first-child {
  font-weight: 600;
  letter-spacing: 0.06em;
}
.route-head > span:first-child::before {
  content: "";
  display: inline-block;
  width: 0;
  height: 0;
  border-left: 4px solid var(--ak-gold);
  border-top: 3px solid transparent;
  border-bottom: 3px solid transparent;
  margin-right: 5px;
  vertical-align: 1px;
}
.route-stage {
  flex: 1 0 100%;
  order: 3;
  color: var(--ak-dim-2);
  font-size: 10px;
  letter-spacing: 0.02em;
  font-variant-numeric: tabular-nums;
}
.route-warn {
  margin: 0;
  font-size: 10px;
  line-height: 1.45;
  color: var(--ak-red);
}
.route-tag {
  color: var(--ak-dim-2);
  font-size: 10px;
  letter-spacing: 0.06em;
}
.route-legend {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}
.route-legend li {
  display: flex;
  align-items: center;
  gap: 5px;
  font-size: 10px;
  color: var(--ak-dim);
}
/* 一条路线一行 = 一个显隐开关（用户 2026-11-21：「每个路线分开，并且可以切换显示/隐藏」） */
.route-toggle {
  display: flex;
  align-items: center;
  gap: 5px;
  width: 100%;
  padding: 2px 5px;
  background: transparent;
  border: 1px solid var(--ak-line);
  border-radius: 0;
  color: var(--ak-dim);
  font-family: inherit;
  font-size: 10px;
  text-align: left;
  cursor: pointer;
  transition: border-color 0.12s;
}
.route-toggle:hover {
  border-color: var(--ak-gold);
}
/* 藏起来的那一行：整体压暗（那行还留着，不然藏了就点不回来） */
.route-toggle.off {
  opacity: 0.45;
}
.route-eye {
  margin-left: auto;
  color: var(--ak-gold);
  letter-spacing: 0.06em;
}
.route-toggle.off .route-eye {
  color: var(--ak-dim-2);
}
.swatch {
  width: 7px;
  height: 7px;
  border-radius: 0;
  flex: none;
}
.route-label {
  color: var(--ak-text);
}
.route-n {
  font-variant-numeric: tabular-nums;
}
.route-empty {
  margin: 0;
  font-size: 10px;
  color: var(--ak-dim-2);
  line-height: 1.5;
}

/* 实机战场底图 */
.stage-wrap {
  position: relative;
  width: 100%;
  overflow: hidden;
  border-radius: 0;
  background: #0b0c0e;
  border: 1px solid var(--ak-line);
}
.stage-img {
  display: block;
  width: 100%;
  height: 100%;
  object-fit: fill; /* 底图本来就是 910×512，容器等比，不会变形 */
}
.stage-svg {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
}

/* ---- 对局记录（ADR-0047）：每位玩家一块可折叠卡片 ---- */
.hud-records {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

/* ---- 历史视图（ADR-0065）：详情卡片容器 + 详情头 + 本局底部的入口 ---- */
/* 卡片容器的存在只为「详情要滚动」：窗口按内容定高，15 回合 × 4 人的卡片不设上限会被
   夹到屏幕外（下半截直接看不见）。本局（live）不加 `.rec-cards-scroll`，高度保持原样。 */
.rec-cards {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
}
.rec-cards-scroll {
  max-height: 520px;
  overflow-y: auto;
  padding-right: 2px;
  scrollbar-width: thin;
}
.rec-cards-scroll::-webkit-scrollbar {
  width: 6px;
}
.rec-cards-scroll::-webkit-scrollbar-thumb {
  background: rgba(234, 230, 218, 0.18);
}
/* 详情头（ADR-0109）：三排 —— 时间 / 结果 / 时长；首领 / 隐藏首领 / 模式；特训。
   底板用信息窗的薄卡（圆角 + 1px 线），强调色只给时间、结果与隐藏首领。 */
.rec-detail-head {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 10px 12px;
  border: 1px solid var(--ia-line-2);
  border-radius: 8px;
  background: var(--ia-bg-1);
}
.rdh-top {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 4px 8px;
  min-width: 0;
}
.rdh-when {
  flex: none;
  color: var(--ia-text);
  font-size: 15px;
  font-weight: 650;
  font-variant-numeric: tabular-nums;
  letter-spacing: 0.01em;
}
.rdh-dur {
  flex: none;
  color: var(--ia-text-3);
  font-size: 11px;
  font-variant-numeric: tabular-nums;
}
/* 结算结论（ADR-0174）：与时间同一行的一颗小标签；没走完（折在 R14/R15 / 提前阵亡）压暗红 */
.rdh-settle {
  flex: none;
  padding: 1px 7px;
  border: 1px solid var(--ia-line-2, #2a2f36);
  border-radius: 6px;
  color: var(--ia-text-2, #b4bac4);
  font-size: 11.5px;
  font-weight: 600;
  white-space: nowrap;
}
.rdh-settle.fail {
  border-color: #5a2a2a;
  color: #c06a6a;
}
/* 删除：与工具栏的返回键同一档文字按钮，悬停 / 上膛才转红（两次确认，ADR-0065 §2.4） */
.rdh-del {
  flex: none;
  height: 24px;
  padding: 0 8px;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--ia-text-3);
  font: inherit;
  font-size: 11px;
  cursor: pointer;
}
.rdh-del:hover {
  background: var(--ia-line-2);
  color: #e06666;
}
.rdh-del.arming {
  background: rgba(224, 102, 102, 0.12);
  color: #e06666;
}
/* 详情头的两栏（ADR-0113）：左 = 首领 + 特训（可换行），右 = 战场底图缩略图 */
.rdh-body {
  display: flex;
  align-items: flex-start;
  gap: 12px;
  min-width: 0;
}
.rdh-left {
  display: flex;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
  flex: 1 1 auto;
}
.rdh-map {
  flex: none;
  width: clamp(96px, 26%, 140px);
  aspect-ratio: 910 / 512;
  overflow: hidden;
  border: 1px solid var(--ia-line-2);
  border-radius: 6px;
  background: var(--ia-bg);
}
.rdh-map-img {
  display: block;
  width: 100%;
  height: 100%;
  object-fit: cover;
}
/* 首领 / 隐藏首领：一枚徽记 + 名字的 facts 行 */
.rdh-facts {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
  min-width: 0;
}
.rdh-fact {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 24px;
  padding: 0 8px;
  border-radius: 6px;
  background: var(--ia-raise);
  color: var(--ia-text);
  font-size: 12px;
  white-space: nowrap;
}
/* 隐藏首领用强调色：名字常常和普通首领一样，只靠图标还不够一眼分开 */
.rdh-fact.hidden {
  color: var(--ia-accent);
}
/* 首领 / 隐藏首领那两枚标签：可点进敌人详情（与图鉴行同一套「头像 + 名字」处理，
   头像用 flex 居中，别让图标比字高半截 —— 用户 2026-12-07：「有点偏上」） */
.rdh-fact-btn {
  appearance: none;
  border: 0;
  font: inherit;
  cursor: pointer;
  text-align: left;
}
.rdh-fact-btn:disabled {
  cursor: default;
}
.rdh-fact-btn:not(:disabled):hover {
  background: var(--ia-hover, var(--ia-raise));
  filter: brightness(1.12);
}
.rdh-fact-img {
  display: block;
  flex: none;
  width: 18px;
  height: 18px;
  border-radius: 4px;
  object-fit: cover;
  background: var(--ia-raise);
}
/* 特训三类：描边 chips（比 facts 弱一档，序号性信息） */
.rdh-types {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
  min-width: 0;
}
.rdh-type {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 22px;
  padding: 0 7px;
  border: 1px solid var(--ia-line-2);
  border-radius: 6px;
  color: var(--ia-text-2);
  font-size: 11px;
  white-space: nowrap;
}
/* 本局盟约（ADR-0154）：**实况窗那套「圆盘 + 名字」网格**（`.bond-row` / `.bond-title` /
   `.bond-items` / `.bond` / `.bond-disc` 全部复用），只按信息窗的宽度把盘与字放大一档。
   可用 = 亮盘（`#0edda8` 填充 + `#012011` 字形，沿用实况窗那份）；
   禁用 = `research/盟约图标渲染定案.md` §6 的**不可用盘**（暗青 `#2c403b` + 浅字 `#cacccc` +
   贴边浅环 `#565c5b`），名字一起压暗 —— 两态是两套色，不是给亮盘加灰滤镜。 */
.rdh-bonds {
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.rdh-bonds .bond-title {
  font-size: 11px;
}
.rdh-bonds .bond-items {
  /* 横向收紧（用户 2026-12-10：「盟约横向间隔小一点」）：列宽 46 → 43、格间距 3 → 2，
     盘放大到 34 之后，两盘之间只剩 ~10px */
  grid-template-columns: repeat(auto-fill, minmax(43px, 1fr));
  gap: 2px;
}
.rdh-bonds .bond {
  gap: 2px;
  color: var(--ia-text);
  font-size: 10px;
}
.rdh-bonds .bond-disc {
  /* 图标再大一档（用户 2026-12-10）：28 → 34 */
  width: 34px;
  height: 34px;
}
.rdh-bonds .bond.banned {
  color: var(--ia-text-3);
}
.rdh-bonds .bond.banned .bond-disc {
  --disc-fill: #2c403b;
  --disc-edge: #3f4a47;
  --disc-rim: #565c5b;
  --disc-glow: rgba(86, 93, 91, 0.18);
  --bond-glyph: #cacccc;
  background: radial-gradient(
    circle closest-side at 50% 50%,
    var(--disc-fill) 0 74%,
    var(--disc-edge) 84%,
    var(--disc-rim) 93%,
    transparent 100%
  );
}
.rdh-meta {
  margin: 0;
  overflow: hidden;
  color: var(--ia-text-4);
  font-size: 11px;
  font-variant-numeric: tabular-nums;
  text-overflow: ellipsis;
  white-space: nowrap;
}
/* 删除失败：卡片还在，只在详情头里补一句红字（换成整块错误会把可看的内容一起藏掉） */
.rec-detail-note {
  margin: 2px 0 0;
  color: #e06666;
  font-size: 9px;
  overflow-wrap: anywhere;
}
/* 一位玩家一块：自己的那块描金边（一眼能认出「这行是我」） */
.rec-player {
  background: rgba(20, 21, 24, 0.9);
  border: 1px solid var(--ak-line);
  clip-path: polygon(0 0, 100% 0, 100% calc(100% - 6px), calc(100% - 6px) 100%, 0 100%);
}
.rec-player.me {
  border-color: #4a3a12;
  background: rgba(28, 26, 20, 0.92);
}
/* 标题条：整条可点（折 / 展） */
.rec-bar {
  display: flex;
  align-items: center;
  gap: 5px;
  width: 100%;
  padding: 3px 5px;
  background: none;
  border: 0;
  color: var(--ak-text);
  font: inherit;
  font-size: 10px;
  text-align: left;
  cursor: pointer;
}
.rec-bar:hover {
  background: rgba(255, 255, 255, 0.04);
}
.rec-caret {
  width: 8px;
  flex: none;
  color: var(--ak-dim);
  font-size: 9px;
}
.rec-who {
  max-width: 92px;
  overflow: hidden;
  font-weight: 600;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.rec-me {
  padding: 0 3px;
  background: #4a3a12;
  color: #f0d48a;
  font-size: 8.5px;
  line-height: 1.5;
}
/* 掉线标记（`connectStateType`）：淡红描边，别抢策略名 / 血量的位置 */
.rec-offline {
  flex: none;
  padding: 0 3px;
  border: 1px solid rgba(208, 106, 106, 0.55);
  color: #d08a8a;
  font-size: 8.5px;
  line-height: 1.5;
  white-space: nowrap;
}
/* 掉线的卡整体压暗一点：数据还在（托管），但别当成活人在打 */
.rec-player.offline .rec-bar {
  opacity: 0.72;
}
/* 策略名：一条玩家在开局选的那条（读到之前写「策略未读到」，不编） */
.rec-band {
  max-width: 88px;
  overflow: hidden;
  color: #9fb6d8;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.rec-band.dim {
  color: #5d6472;
}
.rec-hp {
  flex: none;
  color: #d98a86;
  font-size: 9.5px;
}
.rec-leak {
  flex: none;
  color: #cf9a5a;
  font-size: 9.5px;
}
.rec-leak.zero {
  color: #596070;
}
.rec-body {
  display: flex;
  flex-direction: column;
  gap: 3px;
  padding: 0 5px 5px;
}
/* 「备战区」那一行的小标签 */
.rec-line-h + .rec-faces {
  align-items: center;
}
/* 一回合三行（用户 2026-11-29）：头信息 / 布阵 / 备战区 */
.rec-round {
  display: flex;
  flex-direction: column;
  gap: 1px;
}
/* 第一行：`R7` + 换了的策略 + 激活的盟约 + 商店等级（盟约多的时候整体换行，不挤成一竖条） */
.rec-round-h {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 4px;
  min-width: 0;
  min-height: 16px;
}
/* 第二 / 三行：一排棋子（20×20 一格，按宽度自动换行） */
.rec-line {
  display: flex;
  align-items: flex-start;
  gap: 4px;
  min-width: 0;
}
.rec-line-h {
  flex: none;
  color: var(--ak-dim-2, #625f58);
  font-size: 8.5px;
  line-height: 20px;
  letter-spacing: 0.02em;
}
/* 这一回合换了策略 / 指令的角标（只标变化点） */
.rec-band-at {
  flex: none;
  max-width: 92px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--ak-gold, #e8d3a0);
  font-size: 9px;
  opacity: 0.9;
}
/* 这一回合的商店等级（老存档没有这一格 → 不画） */
.rec-shop {
  flex: none;
  color: var(--ak-dim);
  font-size: 9px;
  font-variant-numeric: tabular-nums;
}
/* 这一回合的生命首末（用户 2026-12-01：「全员掉血的回合明细」）：掉血了才用暗红 */
.rec-hp {
  flex: none;
  color: var(--ak-dim-2, #625f58);
  font-size: 9px;
  font-variant-numeric: tabular-nums;
}
.rec-hp.lost {
  color: #d06a6a;
}
/* 没有回合号的那一行 = 当前这一拍（准备阶段 / 刚进对局） */
.rec-round.now .rec-r {
  color: var(--ak-gold, #e8d3a0);
}
.rec-r {
  width: 24px;
  flex: none;
  color: var(--ak-dim);
  font-size: 9px;
}
.rec-faces {
  display: flex;
  flex: 1 1 auto;
  flex-wrap: wrap;
  gap: 2px;
  min-width: 0;
}
/* 一枚棋子：干员头像 + 右下角阶数（跟棋子页同一种头像的来源） */
.rec-face {
  position: relative;
  width: 20px;
  height: 20px;
  flex: none;
  background: rgba(0, 0, 0, 0.35);
  border: 1px solid var(--ak-line);
}
.rec-face img {
  display: block;
  width: 100%;
  height: 100%;
  object-fit: cover;
  object-position: center top;
}
.rec-face-x {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 100%;
  height: 100%;
  color: var(--ak-dim);
  font-size: 10px;
}
/* **精锐干员**（用户 2026-11-29）：「干员如果是精锐的，用金框显示」—— 棋子数据里 `isGolden`
   就是精锐态（集齐 3 名同名干员合成）。一格只有 20px，所以用金色描边 + 内发光来区分，
   不加尺寸、不改布局。道具本来就是金框（`.rec-face.item`），这里只给干员。 */
.rec-face.elite {
  border-color: var(--ak-gold);
  box-shadow: inset 0 0 0 1px rgba(242, 182, 46, 0.5);
  background: rgba(242, 182, 46, 0.08);
}
/* 道具（装备 / 法术棋子）：和干员一样一格 20×20 —— 里面是解包的道具图标，阶数压在右下角。
   名字不进格子（用户 2026-11-25：「道具的名称不显示」），完整信息在悬停里。
   边框照旧偏金，**备战区（没装上）用虚线**，装上的实线 —— 两者一眼能分开。 */
.rec-face.item {
  display: flex;
  align-items: center;
  justify-content: center;
  border-color: #6b5a2a;
  background: rgba(60, 48, 18, 0.35);
}
/* 道具图标必须 contain + 居中：上面 `.rec-face img` 那套是给**干员头像**的（cover / center top），
   道具图里有竖条（源石溶剂 94×146）—— 用 cover 会把底部裁掉（用户 2026-11-25 实机反馈）。 */
.rec-face.item img {
  object-fit: contain;
  object-position: center;
}
.rec-face.item.bench {
  border-style: dashed;
  background: rgba(60, 48, 18, 0.18);
}
.rec-tier {
  position: absolute;
  right: 0;
  bottom: -1px;
  padding: 0 1px;
  background: rgba(0, 0, 0, 0.72);
  color: #f0d48a;
  font-size: 8px;
  line-height: 1.3;
}
.rec-bonds {
  display: flex;
  flex: 0 1 auto;
  flex-wrap: wrap;
  justify-content: flex-start;
  gap: 3px;
  min-width: 0;
}
/* 一条盟约：字形（白掩码，跟着文字色）+ 层数；激活的亮一点 */
.rec-bond {
  display: inline-flex;
  align-items: center;
  gap: 1px;
  color: #7f8898;
  font-size: 9px;
}
.rec-bond.on {
  color: #e8d3a0;
}
/* 未激活（在场人数没到 `activeCount`）：文字和层数一起灰白，和已激活的金色分开。
   `unmet` 与 `on` 是互补的（`active` 就由「人数达标」算出来，见 `hudRecords.ts::bondView`）。 */
.rec-bond.unmet b {
  color: #c9ced8;
}
/* 层数没读到时写 `?`：宁可承认缺数据，也不把**人数**当层数画出来 */
.rec-bond-na {
  opacity: 0.45;
  font-weight: 400;
}
.rec-bond-n {
  max-width: 46px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.rec-none {
  color: #4e5563;
  font-size: 9px;
}
/* 漏怪明细：一行一只（哪个回合、哪只、是不是召唤物） */
.rec-leaks {
  display: flex;
  flex-direction: column;
  gap: 2px;
  padding-top: 2px;
  border-top: 1px dashed var(--ak-line);
}
/* 对领袖输出（ADR-0116）：实况窗底下一行是**每位玩家**的总伤害比例。 */
.bd-players {
  display: flex;
  flex-wrap: wrap;
  gap: 3px 6px;
  margin-top: 3px;
  padding-top: 3px;
  border-top: 1px dashed var(--ak-line);
  font-size: 9px;
  color: var(--ak-dim-2);
  font-variant-numeric: tabular-nums;
}
.bd-player b {
  color: var(--ak-text);
  font-weight: 700;
}
.bd-player.self b {
  color: var(--ak-gold-hi);
}
/* 对领袖输出（ADR-0116）：对局记录顶部每个首领回合一小节（R14 / R15）。 */
.rec-boss {
  /* R14 / R15 并排成两列（用户 2026-12-07：「榜单 R14、15 放一行，两列，前三竖着排一列」） */
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  align-items: start;
  gap: 6px 10px;
  padding: 6px 8px;
  border: 1px solid var(--ak-line);
  /* 输出这一段也是信息窗里的薄卡：外壳和行都补圆角（ADR-0154，用户 2026-12-10：
     「历史记录输出部分没有圆角」）——与详情头 / 历史行同档，别再是直角盒子。 */
  border-radius: 8px;
}
.rec-boss.single {
  /* 只有 R14（或只有 R15）时别留半张空列：段头还要塞总伤害 / DPS 两个按钮 */
  grid-template-columns: minmax(0, 1fr);
}
.rec-boss-round {
  display: flex;
  flex-direction: column;
  gap: 3px;
}
/* 总伤害 / DPS 两视图切换（ADR-0161 / ADR-0166）：跟在段头「游戏时间」后面，不再单占一行 */
.rec-boss-switch {
  display: inline-flex;
  flex: none;
  gap: 4px;
  margin-left: auto;
}
.rec-boss-switch button {
  padding: 0 5px;
  font-size: 8.5px;
  color: var(--ak-dim-2);
  background: transparent;
  border: 1px solid var(--ak-line);
  border-radius: 4px;
  cursor: pointer;
}
.rec-boss-switch button.on {
  color: #d8b071;
  border-color: rgba(216, 176, 113, 0.6);
  background: rgba(120, 90, 40, 0.25);
}
.rec-boss-h {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  margin: 0;
  font-size: 9.5px;
  color: var(--ak-dim-2);
  font-variant-numeric: tabular-nums;
}
.rec-boss-h-text {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.rec-boss-players {
  display: flex;
  flex-wrap: wrap;
  gap: 3px 5px;
  font-size: 9.5px;
  color: var(--ak-dim-2);
  font-variant-numeric: tabular-nums;
}
.rec-boss-player b {
  color: var(--ak-text);
}
.rec-boss-player i {
  font-style: normal;
  margin-left: 2px;
}
.rec-boss-player.me b {
  color: var(--ak-gold-hi);
}
.rec-boss-top {
  /* 竖排：前三名一人一行（两列并排之后横向排会挤成两行字） */
  display: flex;
  flex-direction: column;
  align-items: stretch;
  gap: 2px;
  font-size: 9.5px;
  color: var(--ak-text);
}
/* 全量干员输出（逐事件聚合）：与「榜单前三」用同一套小标签，外加一条虚线分隔 */
.rec-boss-all {
  /* 我方输出：同样一人一行竖排（与上面「榜单前三」对齐） */
  display: flex;
  flex-direction: column;
  align-items: stretch;
  gap: 2px;
  padding-top: 3px;
  border-top: 1px dashed var(--ak-line);
  font-size: 9.5px;
  color: var(--ak-text);
}
.rec-boss-rank {
  font-size: 9px;
  color: var(--ak-dim-2);
  letter-spacing: 0.04em;
}
/* 结算称号（ADR-0192）：输出区下方单独一张薄卡；一人一行，称号 chip 按维度着色。 */
.rec-titles {
  display: flex;
  flex-direction: column;
  gap: 4px;
  margin-top: 6px;
  padding: 6px 8px;
  border: 1px solid var(--ak-line);
  border-radius: 8px;
}
.rec-titles-h {
  margin: 0;
  font-size: 9px;
  color: var(--ak-dim-2);
  letter-spacing: 0.04em;
}
.rec-title-row {
  display: flex;
  align-items: flex-start;
  gap: 6px;
  min-width: 0;
}
.rec-title-who {
  flex: none;
  width: 84px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 9.5px;
  color: var(--ak-dim-2);
}
.rec-title-list {
  display: flex;
  flex-wrap: wrap;
  gap: 3px;
  min-width: 0;
}
.rec-title-chip {
  display: inline-flex;
  align-items: center;
  height: 16px;
  padding: 0 5px;
  border: 1px solid var(--ak-line);
  border-radius: 5px;
  background: rgba(0, 0, 0, 0.18);
  font-size: 9px;
  color: var(--ak-text);
  white-space: nowrap;
}
/* 档位：高档描金，特殊用虚线描边（不靠颜色单独表达「特殊」）。 */
.rec-title-chip.r-2 {
  border-color: rgba(216, 176, 113, 0.55);
  color: #e3c48c;
}
.rec-title-chip.r-0 {
  border-style: dashed;
  color: #d8b071;
}
/* 维度只染左边一道细边，不抢称号名字的对比度。 */
.rec-title-chip.t-bond { box-shadow: inset 2px 0 0 rgba(14, 221, 168, 0.7); }
.rec-title-chip.t-kill { box-shadow: inset 2px 0 0 rgba(232, 140, 26, 0.7); }
.rec-title-chip.t-equip { box-shadow: inset 2px 0 0 rgba(76, 154, 232, 0.7); }
.rec-title-chip.t-coin { box-shadow: inset 2px 0 0 rgba(214, 186, 90, 0.7); }
.rec-title-chip.t-char { box-shadow: inset 2px 0 0 rgba(176, 124, 222, 0.7); }
.rec-title-chip.t-damage { box-shadow: inset 2px 0 0 rgba(214, 92, 80, 0.7); }
.rec-bd-name em {
  margin-left: 3px;
  font-style: normal;
  font-size: 8.5px;
  color: var(--ak-dim-2);
}
.rec-bd-item {
  /* 一行占满整列（竖排时对齐名字 / 伤害 / 百分比） */
  display: flex;
  align-items: center;
  gap: 3px;
  padding: 0 3px;
  border: 1px solid var(--ak-line);
  border-radius: 5px;
  font-variant-numeric: tabular-nums;
}
.rec-bd-face {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 14px;
  height: 14px;
  flex: none;
  overflow: hidden;
  border-radius: 4px;
  background: rgba(0, 0, 0, 0.35);
  color: var(--ia-text-2);
  font-size: 8px;
}
.rec-bd-face img {
  display: block;
  width: 100%;
  height: 100%;
  object-fit: cover;
  object-position: center top;
}
.rec-bd-face.elite {
  box-shadow: inset 0 0 0 1px #c8a96a;
}
.rec-bd-name {
  /* 竖排两列时，名字吃剩余宽度，伤害 / 百分比自然在右侧对齐 */
  flex: 1 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.rec-bd-dmg {
  font-size: 9.5px;
}
.rec-bd-pct {
  font-size: 9px;
  color: var(--ak-dim-2);
}
/* 记录页「我方」伤害统计：有构成数据的行给一个可悬停的视觉反馈（ADR-0220） */
.rec-bd-item.has-tip:hover,
.rec-bd-item.has-tip:focus-visible {
  border-color: rgba(159, 180, 204, 0.32);
  background: rgba(159, 180, 204, 0.05);
}
.rec-bd-item.has-tip:focus-visible { outline: none; }

/* 实况输出卡：有构成数据的行也给一个可悬停的视觉反馈（ADR-0221） */
.bd-row.has-tip:hover,
.bd-row.has-tip:focus-visible {
  border-radius: 3px;
  background: rgba(242, 182, 46, 0.07);
}
.bd-row.has-tip:focus-visible { outline: none; }

/* ── 伤害统计的图表悬停（ADR-0220 / ADR-0221） ──
   原生 title 画不了图；这里是窗口级的 fixed 卡，位置由脚本按行算、夹进窗口。
   用 --ak-* 随所在窗口的主题走（信息窗中性 / 实况窗金黑）；四类伤害各一色，只画非零的桶。 */
.dmg-tip {
  position: fixed;
  z-index: 44;
  width: 320px;
  max-width: calc(100vw - 16px);
  padding: 12px 14px;
  border: 1px solid var(--ak-line);
  border-radius: 10px;
  background: linear-gradient(180deg, var(--ak-bg-2), var(--ak-bg));
  box-shadow:
    0 18px 46px rgba(0, 0, 0, 0.55),
    0 0 0 1px rgba(255, 255, 255, 0.015) inset;
  color: var(--ak-text);
  font-size: 11px;
  font-variant-numeric: tabular-nums;
  pointer-events: none;
  opacity: 0;
  transition: opacity 0.08s ease;
  --rdt-accent-hi: var(--ak-gold-hi);
  --rdt-phys: #d7b46a;
  --rdt-magic: #7fa8dc;
  --rdt-true: #d5dbe3;
  --rdt-elem: #b18ce0;
}
.dmg-tip.ready { opacity: 1; }
.rdt-head {
  display: flex;
  align-items: center;
  gap: 7px;
  min-width: 0;
  margin-bottom: 11px;
}
.rdt-name {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 13px;
  font-weight: 650;
}
.rdt-spacer { flex: 1; }
.rdt-pill {
  display: inline-flex;
  align-items: center;
  height: 17px;
  flex: none;
  padding: 0 6px;
  border: 1px solid var(--ak-line-2);
  border-radius: 999px;
  color: var(--ak-dim);
  background: rgba(255, 255, 255, 0.015);
  font-size: 8.5px;
  line-height: 1;
}
.rdt-pill.mode {
  border-color: var(--ak-gold-dim);
  color: var(--rdt-accent-hi);
  background: rgba(255, 255, 255, 0.02);
}
.rdt-stat-grid {
  display: grid;
  grid-template-columns: minmax(0, 1fr) auto;
  gap: 7px 12px;
  align-items: end;
}
.rdt-label {
  margin-bottom: 2px;
  color: var(--ak-dim-2);
  font-size: 9px;
  letter-spacing: 0.04em;
}
.rdt-big {
  font-size: 21px;
  font-weight: 650;
  line-height: 1.05;
  letter-spacing: -0.02em;
  white-space: nowrap;
}
.rdt-side {
  display: flex;
  flex-direction: column;
  align-items: flex-end;
  gap: 2px;
  color: var(--ak-dim-2);
  font-size: 8.5px;
  text-align: right;
}
.rdt-side span { white-space: nowrap; }
.rdt-side b {
  color: var(--ak-text);
  font-weight: 600;
  font-variant-numeric: tabular-nums;
}
.rdt-peak b { color: var(--rdt-accent-hi); }
.rdt-divider {
  height: 1px;
  margin: 11px 0 10px;
  background: linear-gradient(90deg, var(--ak-line), transparent);
}
.rdt-chart-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  margin-bottom: 8px;
}
.rdt-chart-title {
  color: var(--ak-dim);
  font-size: 9px;
  letter-spacing: 0.04em;
}
.rdt-source {
  display: inline-flex;
  align-items: center;
  height: 17px;
  padding: 0 6px;
  border: 1px solid var(--ak-line-2);
  border-radius: 999px;
  color: var(--ak-dim-2);
  background: rgba(255, 255, 255, 0.015);
  font-size: 8px;
  white-space: nowrap;
}
.rdt-bars {
  display: flex;
  flex-direction: column;
  gap: 9px;
  margin-top: 4px;
}
.rdt-bar { min-width: 0; }
.rdt-bar.t1 { --rdt-color: var(--rdt-phys); }
.rdt-bar.t2 { --rdt-color: var(--rdt-magic); }
.rdt-bar.t3 { --rdt-color: var(--rdt-true); }
.rdt-bar.t5 { --rdt-color: var(--rdt-elem); }
.rdt-bar-head {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: 8px;
  margin-bottom: 4px;
  font-size: 9px;
}
.rdt-bar-name {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  color: var(--ak-dim);
}
.rdt-dot {
  width: 6px;
  height: 6px;
  border-radius: 2px;
  background: var(--rdt-color);
}
.rdt-bar-value {
  display: inline-flex;
  align-items: baseline;
  gap: 5px;
}
.rdt-bar-value b {
  color: var(--ak-text);
  font-weight: 600;
}
.rdt-bar-value em {
  color: var(--ak-dim-2);
  font-style: normal;
  font-size: 8.5px;
}
.rdt-track {
  width: 100%;
  height: 6px;
  overflow: hidden;
  border-radius: 999px;
  background: var(--ak-line);
}
.rdt-track > span {
  display: block;
  height: 100%;
  border-radius: inherit;
  background: var(--rdt-color);
  box-shadow: 0 0 12px rgba(255, 255, 255, 0.05);
}
.rdt-source-note {
  margin-top: 8px;
  color: var(--ak-dim-2);
  font-size: 8.5px;
  line-height: 1.45;
}
.rdt-note {
  margin: 5px 0 0;
  color: var(--ak-dim);
  font-size: 8.5px;
  line-height: 1.45;
}
.rec-leaks-h {
  color: #cf9a5a;
  font-size: 9px;
}
/* 漏怪段的摘要（漏怪回合数 / 漏 N）：贴着标签右对齐 */
.rec-leaks-head {
  display: flex;
  align-items: center;
  gap: 6px;
  width: 100%;
  margin: 0;
  padding: 0;
  border: 0;
  background: none;
  color: inherit;
  font: inherit;
  text-align: left;
  cursor: pointer;
}
.rec-leaks-head:hover .rec-leaks-h {
  filter: brightness(1.18);
}
.rec-leaks-sum {
  margin-left: auto;
  color: #8d94a3;
  font-size: 9px;
  font-variant-numeric: tabular-nums;
}
.rec-leak-row {
  display: flex;
  align-items: center;
  gap: 4px;
  font-size: 9.5px;
  color: var(--ak-text);
}
.rec-leak-face {
  width: 16px;
  height: 16px;
  flex: none;
  object-fit: cover;
  object-position: center top;
  background: rgba(0, 0, 0, 0.35);
  border: 1px solid var(--ak-line);
}
.rec-leak-name {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
/* 一次性道具的目标干员（ADR-0225）：跟道具名同一行，压暗一档 */
.rec-item-target {
  flex: none;
  max-width: 46%;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: #8d94a3;
  font-size: 9px;
}
/* 驮兽储蓄罐的金币（ADR-0225）：确认到 1~6 才写数字，否则「金币未确认」 */
.rec-item-gain {
  flex: none;
  color: #d8b071;
  font-size: 9px;
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}
/* 商店流水（ADR-0232）：一行一次刷新（整版货物可折行）。卖出提为独立小节（ADR-0233）。 */
.rec-shop-refresh {
  display: flex;
  align-items: flex-start;
  gap: 4px;
  min-width: 0;
  font-size: 9.5px;
  color: var(--ak-text);
}
/* 商店序号最长 `R15·#74`，比漏怪行里的 `R15` 宽：不能沿用 `.rec-r` 的 24px 定宽（会压到货物上）。 */
.rec-shop-seq {
  width: auto;
  white-space: nowrap;
}
.rec-shop-goods {
  display: flex;
  flex-wrap: wrap;
  gap: 2px 6px;
  min-width: 0;
}
.rec-shop-good {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  min-width: 0;
  white-space: nowrap;
}
.rec-shop-good.bought .rec-shop-name,
.rec-shop-good.bought .rec-shop-price {
  opacity: 0.5;
}
.rec-shop-name {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.rec-shop-price {
  flex: none;
  color: #d8b071;
  font-size: 9px;
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}
.rec-shop-plus {
  color: #a8cf9f;
}
.rec-shop-tag {
  flex: none;
  padding: 0 2px;
  border: 1px solid var(--ak-line);
  border-radius: 3px;
  color: #8d94a3;
  font-size: 8px;
  line-height: 1.25;
}
.rec-shop-tag.bought {
  border-color: rgba(207, 154, 90, 0.45);
  color: #cf9a5a;
}
.rec-token {
  padding: 0 2px;
  background: rgba(120, 90, 40, 0.35);
  color: #d8b071;
  font-size: 8.5px;
}
/* 悬赏额外加来的那只：和「召唤」区分开（用户 2026-12-10） */
.rec-bounty {
  background: rgba(140, 60, 45, 0.4);
  color: #e8a07a;
}
/* 同回合同名合并后的只数（用户 2026-12-01：「相同名称的敌人合并一下，简洁一点」） */
.rec-leak-n {
  flex: none;
  color: #c7b48c;
  font-size: 9px;
  font-variant-numeric: tabular-nums;
}
/* 「谁选了第几张」（悬赏块里那一行）：一行小标签，还没选的那几个压暗 */
.bounty-picks {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
  align-items: baseline;
  margin: 0;
  padding: 0;
}
.bounty-picks-h {
  color: var(--ak-dim);
  font-size: 9.5px;
}
.bounty-pick {
  padding: 0 3px;
  border: 1px solid rgba(160, 130, 80, 0.35);
  color: #d8c08a;
  font-size: 9.5px;
  white-space: nowrap;
}
.bounty-pick.dim {
  border-color: rgba(140, 140, 140, 0.25);
  color: var(--ak-dim);
}
/* 选卡那条流水里「这张卡不加怪」时的占位（没有头像）：留一格宽，名字才对得齐 */
.rec-pick-noface {
  width: 14px;
  height: 14px;
  flex: none;
}
/* 非悬赏档的选卡（ADR-0068）：装备 / 法术棋子画解包的客户端图标（和布阵里那排同一套），
   策略奖励没有图就写一个字（`策`），宽度和 14px 头像位对齐，名字照样对得齐。 */
.rec-pick-face {
  width: 14px;
  height: 14px;
  flex: none;
  object-fit: contain;
  background: rgba(0, 0, 0, 0.35);
  border: 1px solid var(--ak-line);
}
.rec-pick-glyph {
  width: 14px;
  height: 14px;
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  background: rgba(120, 90, 40, 0.35);
  color: #d8b071;
  font-size: 8.5px;
  line-height: 1;
}
/* 装备 / 法术的阶数（悬赏卡没有这一格） */
.rec-pick-tier {
  flex: none;
  color: #c7b48c;
  font-size: 9px;
  font-variant-numeric: tabular-nums;
}

/* ══════════════════════════════════════════════════════════════════════════
   信息窗 = 一个「信息类 app」（docs/adr/0092）

   和实况窗是两套语言，刻意分开：实况窗贴在游戏画面上，是方舟金黑的角标面板；信息窗是用户
   主动打开来查东西的阅读器 —— 中性深灰底、字号回到 12~13px、层级靠间距和字重、筛选在顶部、
   搜索框可用（实况窗 focusable:false 不能有输入框，信息窗可以）。

   实现上先把 `--ak-*` 整套重定向到中性色（区块内部那几百条规则不必逐条改），再重写壳层。
   ══════════════════════════════════════════════════════════════════════════ */
.hud.info {
  --ia-bg: #16181c;
  --ia-bg-1: #1a1d22;
  --ia-raise: #1f232a;
  --ia-hover: #1e2228;
  --ia-sel: #23282f;
  --ia-line: #23272e;
  --ia-line-2: #2a2f36;
  --ia-line-3: #343b44;
  --ia-text: #e8eaee;
  --ia-text-2: #a7aeb8;
  --ia-text-3: #737a85;
  --ia-text-4: #565c66;
  /* 唯一一档色相：低饱和冷蓝，只给选中 / 关键数字用（其余全是灰阶） */
  --ia-accent: #9fb4cc;
  --ia-accent-dim: rgba(159, 180, 204, 0.45);
  /* 应用栏高度：详情页从它下沿开始铺（ADR-0092 §9），别在几处硬写 44 */
  --ia-bar-h: 44px;

  --ak-bg: var(--ia-bg);
  --ak-bg-2: var(--ia-raise);
  --ak-line: var(--ia-line-2);
  --ak-line-2: var(--ia-line-3);
  --ak-text: var(--ia-text);
  --ak-dim: var(--ia-text-2);
  --ak-dim-2: var(--ia-text-3);
  --ak-gold: var(--ia-accent);
  --ak-gold-hi: #c3d2e2;
  --ak-gold-dim: var(--ia-accent-dim);
  --ak-red: #c4897a;
  --ak-green: #7fae92;

  padding: 0;
  gap: 0;
  background: var(--ia-bg);
  border: 1px solid var(--ia-line);
  border-radius: 10px;
}
/* 方舟那枚「左上角金线」是角标语言，信息窗不要 */
.hud.info::after {
  display: none;
}
/* 区块统一留白（根节点已经 `padding: 0`，滚动与 sticky 才不会被内边距挤歪） */
.hud.info > .ia-body > section {
  padding: 0 12px 14px;
  min-width: 0;
}

/* ── 应用栏 ── */
.ia-bar {
  position: relative;
  z-index: 40;
  height: var(--ia-bar-h);
  flex: none;
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 0 10px 0 14px;
  background: var(--ia-bg-1);
  border-bottom: 1px solid var(--ia-line);
}
.ia-brand {
  flex: none;
  white-space: nowrap;
  font-size: 13.5px;
  font-weight: 600;
  letter-spacing: 0.01em;
  color: var(--ia-text);
}
.ia-stat {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  flex: none;
  padding: 2px 7px;
  border-radius: 5px;
  background: #20242b;
  color: var(--ia-text-3);
  font-size: 11px;
  white-space: nowrap;
}
.ia-stat i {
  display: block;
  width: 5px;
  height: 5px;
  border-radius: 50%;
  background: var(--ia-text-3);
}
.ia-stat.is-live i {
  background: #6f9b7c;
}
.ia-stat.is-warn i,
.ia-stat.is-error i {
  background: #b3715f;
}
/* 应用栏上的常驻按钮（穿透 / 退出）：不带下拉，状态直接写在按钮上 */
.ia-tbtn {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  flex: none;
  height: 28px;
  padding: 0 9px;
  border: 1px solid var(--ia-line-2);
  border-radius: 7px;
  background: var(--ia-raise);
  color: var(--ia-text-2);
  font: inherit;
  font-size: 11.5px;
  white-space: nowrap;
  cursor: pointer;
}
.ia-tbtn:hover {
  background: var(--ia-line-2);
  color: var(--ia-text);
}
/* 窗口控制组（用户 2026-12-09：「和 windows 窗口的最小化、恢复、关闭一样，合在一起」）：
   设置 / 最小化 / 退出 三枚贴成**一整块**放在应用栏右上角 —— 满高（43px 内容高，等于应用栏
   减掉 1px 下边框）、无间距、无边框无圆角；平时透明，悬停才出底，关那一枚悬停是红底白字，
   和系统 caption 按钮同一手感。`margin-right` 抵消 `.ia-bar` 的右内边距，让它贴住窗口右缘。 */
.ia-winbtns {
  display: inline-flex;
  align-items: stretch;
  flex: none;
  align-self: stretch;
  margin: 0 -10px 0 4px;
}
.ia-winbtn {
  width: 40px;
  display: grid;
  place-items: center;
  padding: 0;
  border: 0;
  border-radius: 0;
  background: transparent;
  color: var(--ia-text-2);
  font: inherit;
  cursor: pointer;
}
.ia-winbtn:hover {
  background: rgba(255, 255, 255, 0.08);
  color: var(--ia-text);
}
/* 设置页开着：齿轮那枚留一档冷色底（不是 hover，是「当前就在这一页」） */
.ia-winbtn.on {
  background: rgba(159, 180, 204, 0.16);
  color: var(--ia-text);
}
.ia-winbtn.danger:hover {
  background: #c42b1c;
  color: #fff;
}
.ia-winbtn svg {
  width: 13px;
  height: 13px;
  fill: none;
  stroke: currentColor;
  stroke-width: 1.7;
  stroke-linecap: round;
  stroke-linejoin: round;
}
.ia-tbtn.danger {
  color: #c4897a;
}
/* 应用栏上的窗口开关（ADR-0099）：`hud` 开着时亮一档 —— 它画的是**意图**，
   游戏不在前台时窗口实际藏着，悬停文案里会说清。 */
.ia-tbtn.on {
  border-color: var(--ia-accent-dim);
  background: rgba(159, 180, 204, 0.12);
  color: var(--ia-text);
}
/* 意图开着、实况窗却被自动隐身（游戏不在前台）：暗一档，悬停文案会说明原因 */
.ia-tbtn.on.wait {
  border-color: var(--ia-line-2);
  background: transparent;
  color: var(--ia-text-2);
}

.ia-tbtn.danger:hover {
  border-color: rgba(196, 137, 122, 0.5);
  background: rgba(196, 137, 122, 0.14);
  color: #d69c8c;
}
/* ≤400：状态标让位（自检胶囊仍然在，出问题看得出来） */
@media (max-width: 400px) {
  .ia-stat {
    display: none;
  }
}

/* ── 分段 Tab ── */
.ia-tabs {
  position: relative;
  z-index: 39;
  height: 44px;
  flex: none;
  display: flex;
  gap: 2px;
  padding: 0 8px;
  background: var(--ia-bg-1);
  border-bottom: 1px solid var(--ia-line);
}
.ia-tab {
  position: relative;
  padding: 0 12px;
  border: 0;
  background: transparent;
  color: var(--ia-text-3);
  font: inherit;
  font-size: 12.5px;
  font-weight: 500;
  cursor: pointer;
}
.ia-tab:hover {
  color: var(--ia-text-2);
}
.ia-tab.on {
  color: var(--ia-text);
}
.ia-tab.on::after {
  content: "";
  position: absolute;
  left: 10px;
  right: 10px;
  bottom: 0;
  height: 2px;
  border-radius: 2px 2px 0 0;
  background: var(--ia-accent);
}

/* ── 工具栏 ── */
.ia-tools {
  position: relative;
  z-index: 38;
  height: 48px;
  flex: none;
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 0 12px;
  background: var(--ia-bg);
  border-bottom: 1px solid var(--ia-line);
}
.ia-h1 {
  font-size: 13px;
  font-weight: 600;
  white-space: nowrap;
}
.ia-sub {
  font-size: 11px;
  color: var(--ia-text-3);
  white-space: nowrap;
  font-variant-numeric: tabular-nums;
}
.ia-view {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  padding: 2px;
  flex: none;
  border-radius: 7px;
  background: var(--ia-raise);
}
.ia-view button {
  width: 26px;
  height: 24px;
  display: grid;
  place-items: center;
  border: 0;
  border-radius: 5px;
  background: transparent;
  color: var(--ia-text-3);
  cursor: pointer;
}
.ia-view button:hover {
  color: var(--ia-text-2);
}
.ia-view button.on {
  background: var(--ia-line-2);
  color: var(--ia-text);
}
.ia-view svg {
  width: 13px;
  height: 13px;
}
/* 历史的两级返回键（ADR-0108 / ADR-0109）：文字按钮，与工具栏标题同一行 */
.ia-back {
  height: 24px;
  flex: none;
  padding: 0 7px;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--ia-text-2);
  font: inherit;
  font-size: 11.5px;
  letter-spacing: 0.02em;
  white-space: nowrap;
  cursor: pointer;
}
.ia-back:hover {
  background: var(--ia-line-2);
  color: var(--ia-text);
}

/* ── 敌人图鉴：筛选条 + 网格 / 列表 ── */
.ia-filters {
  position: sticky;
  top: 0;
  z-index: 37;
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 3px;
  /* 高度跟着换行长：窗口缩窄时多出一行，**没有哪个类型会被横滚藏起来** */
  min-height: 40px;
  margin: 0 -12px;
  padding: 8px 12px;
  background: var(--ia-bg);
  border-bottom: 1px solid var(--ia-line);
}
.ia-chip {
  height: 24px;
  flex: none;
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 0 7px;
  border: 1px solid var(--ia-line-2);
  border-radius: 6px;
  background: transparent;
  color: var(--ia-text-3);
  font: inherit;
  font-size: 11.5px;
  cursor: pointer;
}
.ia-chip:hover {
  color: var(--ia-text-2);
  border-color: var(--ia-line-3);
}
.ia-chip.on {
  background: #272c33;
  border-color: var(--ia-line-3);
  color: var(--ia-text);
}
/* 首领徽记裁掉了原图那圈光晕，图形本体顶到框顶，和类型图标并排时看着偏上；
   这里只下移 1px 做视觉对齐（裁切本身不动，历史卡片里的位置不受影响）。 */
.ia-chip :deep(.ia-boss-chip) {
  position: relative;
  top: 1px;
}

/* ── 棋子图鉴的盟约筛选（用户 2026-12-06 选 A）：两枚胶囊 + 展开一组 chips ──
   收起态只占这一行 40px；附加盟约 15 项摊开要 2~3 行，所以默认不摊（这条筛选条还是 sticky 的）。 */
.ia-pills {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  flex: none;
}
.ia-pill {
  height: 26px;
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 0 8px;
  border: 1px solid var(--ia-line-2);
  border-radius: 7px;
  background: var(--ia-raise);
  color: var(--ia-text-3);
  font: inherit;
  font-size: 11.5px;
  white-space: nowrap;
  cursor: pointer;
}
.ia-pill:hover {
  color: var(--ia-text-2);
  border-color: var(--ia-line-3);
}
/* 展开着 / 已经选了条件：一档冷蓝，收起后也看得出「这一组不是全部」 */
.ia-pill.on {
  border-color: var(--ia-accent-dim);
  background: rgba(159, 180, 204, 0.12);
  color: var(--ia-text);
}
.ia-chev {
  width: 10px;
  height: 10px;
  flex: none;
  opacity: 0.7;
  transition: transform 0.15s;
}
.ia-chev.up {
  transform: rotate(180deg);
}
/* 展开的 chips 面板：换行铺开、不横滚。**它就是筛选条的第二行**（用户 2026-12-09：
   「过滤 tag 应该和过滤列表在一起，而不是在图鉴条目区」）—— `flex-basis: 100%` 让它整行落在
   胶囊下面、同吃筛选条的底与下边框，条目区从筛选条下面才开始。跟着筛选条一起 sticky。 */
.ia-chipgroup {
  flex: 1 1 100%;
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px 3px;
  padding: 6px 0 0;
}
.ia-chipgroup .ia-chip.on {
  border-color: var(--ia-accent-dim);
  background: rgba(159, 180, 204, 0.12);
  color: var(--ia-text);
}
.ia-clear {
  height: 24px;
  padding: 0 8px;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--ia-text-3);
  font: inherit;
  font-size: 11px;
  cursor: pointer;
}
.ia-clear:hover {
  background: var(--ia-line-2);
  color: var(--ia-text);
}
.ia-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(96px, 1fr));
  gap: 12px 10px;
  padding-top: 12px;
}
.ia-tile {
  position: relative;
  aspect-ratio: 1 / 1;
  padding: 0;
  border: 1px solid transparent;
  border-radius: 6px;
  overflow: hidden;
  background: var(--ia-raise);
  cursor: pointer;
}
.ia-tile:hover {
  border-color: var(--ia-line-3);
}
.ia-tile.mine {
  box-shadow: inset 0 0 0 1px var(--ia-accent-dim);
}
.ia-tile-img {
  display: block;
  width: 100%;
  height: 100%;
  object-fit: cover;
}
.ia-tile-badge,
.ia-tile-mine {
  position: absolute;
  top: 4px;
  padding: 1px 4px;
  border-radius: 3px;
  background: rgba(10, 12, 15, 0.72);
  color: #cfd6df;
  font-size: 9.5px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
}
.ia-tile-badge {
  left: 4px;
}
.ia-tile-mine {
  right: 4px;
  font-weight: 500;
}
.ia-tile-name {
  position: absolute;
  left: 0;
  right: 0;
  bottom: 0;
  padding: 16px 6px 5px;
  color: #fff;
  font-size: 11.5px;
  font-weight: 500;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  background: linear-gradient(to top, rgba(8, 10, 12, 0.9), rgba(8, 10, 12, 0.5) 55%, transparent);
}
.ia-rows {
  display: flex;
  flex-direction: column;
  padding-top: 2px;
}
.ia-row {
  display: grid;
  grid-template-columns: 32px 1fr auto;
  align-items: center;
  gap: 10px;
  height: 48px;
  padding: 0 4px;
  border: 0;
  border-bottom: 1px solid #1f232a;
  background: transparent;
  color: inherit;
  font: inherit;
  text-align: left;
  cursor: pointer;
}
.ia-row:hover {
  background: var(--ia-hover);
}
/* 分组小标题（首领的「最终领袖 / 隐秘核心」） */
.ia-group-h {
  margin: 6px 0 2px;
  padding: 0 2px;
  font-size: 11px;
  font-weight: 600;
  letter-spacing: 0.04em;
  color: var(--ia-dim);
}
.ia-group-h.hidden {
  color: var(--ia-accent);
}
.ia-rows .ia-group-h:first-child {
  margin-top: 0;
}
.ia-row-img {
  display: block;
  width: 32px;
  height: 32px;
  border-radius: 4px;
  object-fit: cover;
  background: var(--ia-raise);
}
.ia-row-main {
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 1px;
}
.ia-row-title {
  font-size: 13px;
  font-weight: 500;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.ia-row-meta {
  font-size: 11.5px;
  color: var(--ia-text-3);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.ia-row-end {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  font-size: 11.5px;
  color: var(--ia-text-3);
  font-variant-numeric: tabular-nums;
}
.ia-chev {
  color: var(--ia-text-4);
}
.ia-empty {
  padding: 48px 16px;
  text-align: center;
}
.ia-empty b {
  display: block;
  margin-bottom: 5px;
  color: var(--ia-text-2);
  font-size: 13px;
  font-weight: 600;
}
.ia-empty span {
  color: var(--ia-text-4);
  font-size: 11.5px;
}
.ia-empty.sm {
  padding: 20px 8px;
  text-align: left;
}
/* ── 设置浮窗（ADR-0142，用户 2026-12-09：「设置页不要单独一个 tab，搞个浮窗」）──
   齿轮点开的一张浮卡：应用栏让出来，Tab / 工具栏 / 正文压在遮罩下面；点卡外或右上 ✕ 收起。
   z-index 要高过详情页（45）——两张遮罩不并存，但别让详情从设置下面穿出来。 */
.set-mask {
  position: fixed;
  inset: 0;
  z-index: 46;
  display: flex;
  align-items: flex-start;
  justify-content: center;
  padding: 26px 16px;
  background: rgba(6, 8, 10, 0.62);
}
.hud.info .set-mask {
  inset: var(--ia-bar-h) 0 0;
}
.set-card {
  width: min(360px, 100%);
  max-height: 100%;
  overflow-y: auto;
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 10px 12px 12px;
  border: 1px solid var(--ia-line-3);
  border-radius: 10px;
  background: var(--ia-bg-1);
  box-shadow: 0 18px 40px rgba(0, 0, 0, 0.55);
  color: var(--ia-text);
}
.set-head {
  display: flex;
  align-items: center;
  gap: 8px;
}
.set-head b {
  flex: 1;
  font-size: 12.5px;
  font-weight: 600;
  letter-spacing: 0.04em;
}
.set-x {
  flex: none;
  width: 22px;
  height: 22px;
  display: grid;
  place-items: center;
  padding: 0;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--ia-text-3);
  font: inherit;
  font-size: 11px;
  cursor: pointer;
}
.set-x:hover {
  background: var(--ia-line-2);
  color: var(--ia-text);
}
/* 设置浮窗里的分组（ADR-0143）：组头 + 一行一项。开 / 关用原生 checkbox，
   不另画开关 —— 这一版只有「显示 / 默认折叠」两种布尔，画自定义开关反而更费解。 */
.set-group {
  display: flex;
  flex-direction: column;
  gap: 0;
}
.set-group-h {
  margin: 8px 0 2px;
  color: var(--ia-text-3);
  font-size: 11px;
  letter-spacing: 0.06em;
}
.set-group-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  margin: 8px 0 2px;
}
.set-group-head .set-group-h {
  margin: 0;
}
.set-row {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 5px 0;
  border-top: 1px solid var(--ia-line);
}
.set-group-h + .set-row {
  border-top: 0;
}
.set-k {
  flex: none;
  color: var(--ia-text-2);
  font-size: 11.5px;
}
.set-v {
  flex: none;
  width: 46px;
  text-align: right;
  color: var(--ia-text);
  font-size: 11.5px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
}
/* 宽度滑杆：细轨 + 冷蓝圆点（全局只有这一档色相，见 `--ia-accent`） */
.set-range {
  flex: 1 1 auto;
  min-width: 0;
  height: 2px;
  appearance: none;
  border-radius: 2px;
  background: var(--ia-line-3);
  outline: none;
}
.set-range::-webkit-slider-thumb {
  appearance: none;
  width: 12px;
  height: 12px;
  border: 0;
  border-radius: 50%;
  background: var(--ia-accent);
  cursor: pointer;
}
.set-tgl {
  flex: none;
  display: inline-flex;
  align-items: center;
  gap: 4px;
  color: var(--ia-text-3);
  font-size: 11px;
  white-space: nowrap;
  cursor: pointer;
}
.set-tgl input {
  margin: 0;
  accent-color: var(--ia-accent);
  cursor: pointer;
}
.set-tgl input:disabled {
  cursor: default;
  opacity: 0.45;
}
/* 设置里的两档分段（信息窗退出按钮，ADR-0235）：选中的一档冷蓝描边 */
.set-seg {
  flex: none;
  display: inline-flex;
  gap: 2px;
}
.set-seg-btn {
  height: 24px;
  padding: 0 8px;
  border: 1px solid var(--ia-line-2);
  border-radius: 6px;
  background: transparent;
  color: var(--ia-text-3);
  font: inherit;
  font-size: 11px;
  cursor: pointer;
}
.set-seg-btn:hover {
  border-color: var(--ia-line-3);
  color: var(--ia-text-2);
}
.set-seg-btn.on {
  border-color: var(--ia-accent-dim);
  background: rgba(159, 180, 204, 0.14);
  color: var(--ia-text);
}
/* 「被占用」：那条热键没登记上（别的程序占着同一个组合）—— 只写状态，不写怎么办 */
.set-warn {
  flex: none;
  color: #cf9a5a;
  font-size: 11px;
}
/* 键帽（ADR-0144）：点一下进入录制，录制中亮一档冷色 */
.set-key {
  flex: none;
  min-width: 96px;
  height: 24px;
  padding: 0 8px;
  border: 1px solid var(--ia-line-2);
  border-radius: 6px;
  background: var(--ia-raise);
  color: var(--ia-text);
  font: inherit;
  font-size: 11px;
  font-variant-numeric: tabular-nums;
  cursor: pointer;
}
.set-key:hover {
  border-color: var(--ia-line-3);
}
.set-key.on {
  border-color: var(--ia-accent-dim);
  background: rgba(159, 180, 204, 0.14);
}
/* OBS 浏览器源（ADR-0226）：端口输入 / 地址 / 复制 */
.set-num {
  flex: none;
  width: 72px;
  height: 24px;
  padding: 0 6px;
  border: 1px solid var(--ia-line-2);
  border-radius: 6px;
  background: var(--ia-raise);
  color: var(--ia-text);
  font: inherit;
  font-size: 11px;
  font-variant-numeric: tabular-nums;
}
.set-num:disabled {
  opacity: 0.45;
}
.set-url {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--ia-text);
  font-size: 11px;
  font-variant-numeric: tabular-nums;
  user-select: text;
}
.set-copy {
  flex: none;
  height: 24px;
  padding: 0 8px;
  border: 1px solid var(--ia-line-2);
  border-radius: 6px;
  background: var(--ia-raise);
  color: var(--ia-text);
  font: inherit;
  font-size: 11px;
  cursor: pointer;
}
.set-copy:hover {
  border-color: var(--ia-line-3);
}
/* 页脚：版本 / 数据包 —— 只读，一行小字 */
.set-foot {
  display: flex;
  gap: 10px;
  flex-wrap: wrap;
  margin: 10px 0 0;
  padding-top: 8px;
  border-top: 1px solid var(--ia-line);
  color: var(--ia-text-4);
  font-size: 10.5px;
}
/* 换季（ADR-0187）：数据包与这一局不同季 —— 只改颜色，不加引导文案（与「被占用」同一档） */
.set-foot .warn {
  color: #cf9a5a;
}
/* 设置组里的一行状态（如「已写入 N 名」）：只报结果，不写操作引导 */
.set-note {
  margin: 2px 0 0;
  color: var(--ia-text-4);
  font-size: 10.5px;
  line-height: 1.4;
}
/* 信息窗退出按钮的二次确认卡（ADR-0235）：盖住整窗，取消在左、红色退出在右 */
.exit-mask {
  position: fixed;
  inset: 0;
  z-index: 50;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 16px;
  background: rgba(6, 8, 10, 0.62);
}
.exit-card {
  width: min(260px, 100%);
  padding: 14px;
  border: 1px solid var(--ia-line-3);
  border-radius: 10px;
  background: var(--ia-bg-1);
  box-shadow: 0 18px 40px rgba(0, 0, 0, 0.55);
  color: var(--ia-text);
}
.exit-title {
  margin: 0 0 12px;
  font-size: 13px;
  font-weight: 600;
}
.exit-actions {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
}
.exit-btn {
  height: 26px;
  padding: 0 14px;
  border: 1px solid var(--ia-line-2);
  border-radius: 6px;
  background: var(--ia-raise);
  color: var(--ia-text);
  font: inherit;
  font-size: 12px;
  cursor: pointer;
}
.exit-btn:hover {
  border-color: var(--ia-line-3);
}
.exit-btn.danger {
  border-color: #7a3630;
  background: #b23a2b;
  color: #fff;
}
.exit-btn.danger:hover {
  background: #c42b1c;
}
.ia-dim {
  color: var(--ia-text-4);
  font-size: 11.5px;
}

/* ── 对局记录：回合表（ADR-0092） ── */
.hud.info .hud-records > .section-head {
  display: none;
}
.hud.info .rec-player {
  border: 1px solid var(--ia-line-2);
  border-radius: 8px;
  background: var(--ia-bg-1);
  overflow: hidden;
  margin-bottom: 6px;
}
.hud.info .rec-player.me {
  border-color: #3a4552;
}
.hud.info .rec-bar {
  padding: 9px 10px;
  border: 0;
  border-radius: 0;
  background: transparent;
}
.hud.info .rec-bar:hover {
  background: var(--ia-hover);
}
.hud.info .rec-body {
  padding: 0 10px 10px;
}
.hud.info .ia-table {
  width: 100%;
  border-collapse: collapse;
  table-layout: fixed;
}
.ia-table th {
  /* 列间距收窄（用户 2026-12-06）：横向 8 → 4，把宽度留给盟约那一列 */
  padding: 6px 4px;
  border-bottom: 1px solid var(--ia-line-2);
  background: var(--ia-bg);
  color: var(--ia-text-3);
  font-size: 10.5px;
  font-weight: 500;
  letter-spacing: 0.05em;
  text-align: left;
  white-space: nowrap;
}
/* 除盟约列外一律**居中**（用户 2026-12-06：「列内容除了盟约都居中」）：回合 / 商店 / 漏 / 兜
   的表头与单元格共用同一个类，所以只改这一处就两边一起居中了；盟约列保持左对齐（内容最长）。 */
.ia-table th.c-r,
.ia-table td.c-r,
.ia-table th.c-n,
.ia-table td.c-n {
  text-align: center;
}
/* 盟约列吃掉剩下的宽度（那一列内容最多）；四个数字列收到刚好放得下 */
.ia-table .c-r {
  width: 40px;
}
.ia-table .c-n {
  width: 40px;
}
.ia-table .c-n.wide {
  width: 52px;
}
.ia-table td {
  padding: 6px 4px;
  border-bottom: 1px solid #1f232a;
  font-size: 12px;
  vertical-align: middle;
}
.ia-table td.c-r {
  color: var(--ia-text-2);
  font-variant-numeric: tabular-nums;
}
.ia-table td.c-n {
  color: var(--ia-text-2);
  font-variant-numeric: tabular-nums;
}
.ia-table td.c-n.lost {
  color: var(--ia-text);
}
.ia-trow {
  cursor: pointer;
}
.ia-trow:hover td {
  background: var(--ia-hover);
}
.ia-trow.open td {
  background: #1b1f25;
}
.ia-bonds {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 2px 8px;
}
/* 一条盟约：字形（白掩码，跟着文字色）+ 层数。
   **激活 / 未激活要一眼分开**（用户 2026-12-06：「盟约激活，没激活区分不够明显」）：
   激活 = 正常亮度 + 强调色层数；未激活 = 整条压暗到 40%（字形和数字一起淡下去），
   不再只差一档灰（`--ia-text-2` vs `--ia-text-3` 差得太细，实机几乎看不出来）。 */
.ia-bond {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  color: var(--ia-text);
  font-size: 10.5px;
}
.ia-bond b {
  font-weight: 600;
  color: var(--ia-accent);
}
.ia-bond.unmet {
  opacity: 0.4;
}
.ia-bond.unmet b {
  font-weight: 500;
  color: var(--ia-text-3);
}
.ia-bandat {
  color: var(--ia-accent);
  font-size: 10.5px;
}
.ia-texp td {
  padding: 0;
  background: #191c21;
}
.ia-lineup {
  display: flex;
  flex-wrap: wrap;
  /* 顶对齐：干员块的高度不一样（2 栏 46、6 栏 62），居中对齐会让头像上下错开 */
  align-items: flex-start;
  gap: 6px;
  padding: 8px 10px;
}
.ia-lineup-h {
  width: 100%;
  color: var(--ia-text-4);
  font-size: 10.5px;
}
/* 一回合的出怪配置（ADR-0154）：布阵上方一行 —— 与布阵同一套底，靠一条虚实线分开；
   一名敌人一枚 chip（头像 + 名字 + ×N）。**×1 也画**：这是「这一回合的配置表」，不是实时卡片，
   省掉 ×1 会看成「只数没读到」。 */
.ia-spawn {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px 8px;
  padding: 8px 10px 4px;
  border-bottom: 1px dashed #262b33;
}
.ia-spawn-h {
  width: 100%;
  color: var(--ia-text-4);
  font-size: 10.5px;
}
.ia-spawn-unit {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 22px;
  padding: 0 6px 0 4px;
  border: 1px solid var(--ia-line-2);
  border-radius: 5px;
  background: var(--ia-bg-1);
  color: var(--ia-text-2);
  font-size: 10.5px;
  white-space: nowrap;
}
.ia-spawn-face {
  display: block;
  flex: none;
  width: 16px;
  height: 16px;
  border-radius: 3px;
  object-fit: cover;
  background: var(--ia-raise);
}
.ia-spawn-n {
  color: var(--ia-accent);
  font-weight: 600;
  font-variant-numeric: tabular-nums;
}
.ia-unit {
  position: relative;
  width: 32px;
  height: 32px;
  flex: none;
  border-radius: 3px;
  overflow: hidden;
  background: var(--ia-raise);
}
.ia-unit img {
  display: block;
  width: 100%;
  height: 100%;
  object-fit: cover;
}
/* 一名干员一块：头像在上、装备栏在下（用户 2026-12-06：「每个棋子有两个装备栏，放在头像下方」）。
   栏位按规则画满（默认 2，「大丑」6），空栏也占位，才看得出还能装几件。 */
.ia-slot-unit {
  display: inline-flex;
  flex-direction: column;
  align-items: center;
  gap: 2px;
  flex: none;
}
.ia-slots {
  display: flex;
  flex-wrap: wrap;
  justify-content: center;
  gap: 2px;
  max-width: 32px;
}
/* 「大丑」六个栏：一行放不下，折成两行（3 + 3） */
.ia-slot-unit:has(.ia-slot:nth-child(3)) .ia-slots {
  max-width: 49px;
}
.ia-slot {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  /* 15 × 2 + 2 = 32：两个栏正好与头像同宽，方块边缘对得齐 */
  width: 15px;
  height: 15px;
  flex: none;
  border-radius: 2px;
  background: rgba(255, 255, 255, 0.04);
}
.ia-slot.empty {
  border: 1px dashed rgba(200, 210, 224, 0.14);
  background: transparent;
}
.ia-unit.elite {
  box-shadow: inset 0 0 0 1px #c8a96a;
}
.ia-unit-tier {
  position: absolute;
  right: 0;
  bottom: 0;
  padding: 0 2px;
  background: rgba(8, 10, 12, 0.8);
  color: #cfd6df;
  font-size: 8px;
}
.ia-unit-x {
  display: grid;
  place-items: center;
  height: 100%;
  color: var(--ia-text-2);
  font-size: 10.5px;
  line-height: 1.05;
  text-align: center;
}
/* 历史列表 / 详情头 / 本局底部入口：跟中性色走（详情头自己是一张薄卡，padding 由它的规则给，ADR-0109） */
.hud.info .chip-btn {
  border-color: var(--ia-line-2);
  color: var(--ia-text-2);
}
.hud.info .chip-btn:hover:not(:disabled) {
  border-color: var(--ia-line-3);
  background: var(--ia-line-2);
  color: var(--ia-text);
}

/* 棋子图鉴在信息窗里**不再自带滚动**：`ChessDex` 原来那套是给 460 高的浮窗用的
   （`height: 460px; max-height: 460px; overflow: auto`），套在可缩放窗口里就成了「框里滚」。
   ⚠ 这些选择器落在子组件里，必须 `:deep()` —— 否则编译出来的 `[data-v-*]` 是 HudApp 的，
   子组件内部的节点上没有它，规则一条都不会命中。 */
.hud.info .hud-chess .ia-filters {
  margin-bottom: 12px;
}
.hud.info .chess-dex,
.hud.info .chess-dex :deep(.chess-grid),
.hud.info .chess-dex :deep(.row-list) {
  height: auto;
  max-height: none;
  overflow: visible;
}
/* 自检胶囊是方舟金框那套，在信息窗里跟中性色走（同样是子组件内部的节点） */
.hud.info :deep(.selfcheck .chip) {
  border-color: var(--ia-line-2);
  color: var(--ia-text-2);
}
.hud.info :deep(.selfcheck .chip:hover),
.hud.info :deep(.selfcheck .chip.on) {
  border-color: var(--ia-line-3);
  background: var(--ia-line-2);
  color: var(--ia-text);
}

/* 敌人 / 棋子 这两块原来都是 `display: flex` 的容器（浮窗时代按一行行码 chips 用）；
   信息窗里它们是普通文档流，网格 / 表格才拿得到整行宽度。 */
.hud.info .hud-enemies,
.hud.info .hud-chess {
  display: block;
}
/* 空态在信息应用里是「居中一小块说明」，不是贴左的一行灰字 */
.hud.info .hud-records > .hud-empty,
.hud.info .hud-enemies > .hud-empty {
  padding: 40px 8px;
  text-align: center;
  color: var(--ia-text-3);
  font-size: 12px;
}

/* 转储这块自带一个 `section-head`（浮窗时代的「内存转储（临时）」），工具栏已经写了标题 */
.hud.info .hud-debug > .section-head {
  display: none;
}

/* ══════════════════════════════════════════════════════════════════════════
   详情 = 一页（ADR-0092 §9）：敌人与棋子两个详情在信息窗里**同一套**

   用户 2026-12-06：「棋子详情页把标题栏露出来」「敌人详情页和棋子详情页对齐」。
   所以两块都从应用栏下沿开始铺（`--ia-bar-h`），应用栏里的标题 / 状态 / 自检 / 穿透 / 退出
   一直在、不被详情盖住；头部也统一成「头像 44 + 名字 + 副标题 + 右上返回」，
   返回文字写清回到哪一页（`‹ 敌人图鉴` / `‹ 棋子图鉴`），不再是一枚 ✕。
   ══════════════════════════════════════════════════════════════════════════ */
.hud.info .detail-mask {
  inset: var(--ia-bar-h) 0 0;
  /* 壳层的 Tab / 工具栏 / 筛选条都是 `z-index: 37~39` 的固定行：遮罩必须压过它们，
     否则详情会从这些行**下面**穿过去（正是 2026-12-06 用户看到的「标题栏没让出来」） */
  z-index: 45;
  align-items: stretch;
  justify-content: stretch;
  padding: 0;
  background: var(--ia-bg);
}
.hud.info .detail-card {
  max-height: 100%;
  padding: 12px 12px 24px;
  border: 0;
  border-radius: 0;
  background: transparent;
  gap: 8px;
}
.hud.info .detail-avatar {
  width: 44px;
  height: 44px;
}
/* 副标题两页同一档（棋子整页那份也是 11px，见 ChessDex `.cd-mask.sheet .cd-sub`） */
.hud.info .detail-sub {
  font-size: 11px;
}
.hud.info .detail-mask .chip-btn {
  height: 24px;
  border-color: var(--ia-line-2);
  color: var(--ia-text-2);
}
/* 棋子的整页（子组件内部节点，必须 `:deep()`）也要让出应用栏 */
.hud.info .chess-dex :deep(.cd-mask.sheet) {
  top: var(--ia-bar-h);
  background: var(--ia-bg);
}
.hud.info .chess-dex :deep(.cd-mask.sheet .cd-card) {
  padding: 12px 12px 24px;
}

/* ══════════════════════════════════════════════════════════════════════════
   实况窗外观设置（ADR-0236）—— 设置浮窗里的「实况窗外观」组
   ══════════════════════════════════════════════════════════════════════════ */
.set-font-head,
.set-font-row {
  display: grid;
  grid-template-columns: 94px minmax(0, 1fr) minmax(0, 1fr) 36px;
  gap: 6px;
  align-items: center;
}
.set-font-head {
  padding: 4px 0 2px;
  color: var(--ia-text-4);
  font-size: 10px;
  letter-spacing: 0.02em;
}
.set-font-head span:nth-child(n + 2) {
  text-align: right;
  padding-right: 2px;
}
.set-font-row {
  min-height: 31px;
  border-top: 1px solid var(--ia-line);
}
.set-font-tier {
  display: flex;
  flex-direction: column;
  gap: 1px;
  min-width: 0;
  line-height: 1.2;
}
.set-font-tier b {
  font-size: 11.5px;
  font-weight: 600;
  color: var(--ia-text);
  letter-spacing: 0.02em;
}
.set-font-tier small {
  font-size: 9.5px;
  color: var(--ia-text-4);
  letter-spacing: 0.01em;
  white-space: nowrap;
}
.set-font-ctl {
  display: flex;
  align-items: center;
  gap: 4px;
  min-width: 0;
}
.set-font-ctl .set-range {
  flex: 1 1 auto;
  min-width: 0;
  width: auto;
}
.set-font-val {
  flex: none;
  width: 30px;
  text-align: right;
  color: var(--ia-text-2);
  font-size: 10.5px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
}
.set-font-color {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 2px;
  min-width: 0;
  height: 22px;
}
.set-font-pick {
  position: relative;
  flex: none;
  display: block;
  width: 20px;
  height: 20px;
  overflow: hidden;
  border: 1px solid var(--ia-line-2);
  border-radius: 5px;
  background: var(--ia-raise);
  cursor: pointer;
}
.set-font-pick:hover {
  border-color: var(--ia-accent-dim);
}
.set-font-swatch {
  display: block;
  width: 100%;
  height: 100%;
}
.set-font-orig {
  flex: none;
  width: 14px;
  height: 20px;
  padding: 0;
  border: 0;
  background: transparent;
  color: var(--ia-text-3);
  font: inherit;
  font-size: 11px;
  line-height: 20px;
  cursor: pointer;
}
.set-font-orig:hover {
  color: var(--ia-text);
}
.set-hr {
  height: 1px;
  margin: 8px 0 3px;
  background: var(--ia-line);
}
.set-sub-h {
  margin: 6px 0 2px;
  color: var(--ia-text-3);
  font-size: 10.5px;
  letter-spacing: 0.06em;
}
.set-color {
  position: relative;
  flex: none;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 24px;
  padding: 0 6px 0 4px;
  border: 1px solid var(--ia-line-2);
  border-radius: 6px;
  background: var(--ia-raise);
  color: var(--ia-text-2);
  font-size: 10.5px;
  font-variant-numeric: tabular-nums;
  cursor: pointer;
}
.set-color-input {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  padding: 0;
  border: 0;
  opacity: 0;
  cursor: pointer;
}
.set-color.off {
  opacity: 0.45;
  cursor: default;
}
.set-color.off .set-color-input {
  cursor: default;
}
.set-color-chip {
  width: 16px;
  height: 16px;
  flex: none;
  border-radius: 4px;
  border: 1px solid rgba(255, 255, 255, 0.18);
  box-shadow: inset 0 0 0 1px rgba(0, 0, 0, 0.35);
}
.set-color-hex {
  letter-spacing: 0.03em;
}
.set-range:disabled {
  opacity: 0.45;
  cursor: default;
}
.set-reset {
  margin-left: auto;
  padding: 2px 0 0;
  border: 0;
  background: transparent;
  color: var(--ia-text-4);
  font: inherit;
  font-size: 10px;
  cursor: pointer;
}
.set-reset:hover {
  color: var(--ia-text-2);
}

/* ══════════════════════════════════════════════════════════════════════════
   实况窗外观（ADR-0236）—— 只在桌面实况窗根节点带 [data-lv-style] 时命中。

   字体：四级各自 `--lv-fs-*`（倍率）与 `--lv-op-*`（百分比）。文字透明度用
   -webkit-text-fill-color + color-mix 改字形填充的 alpha，不改 color（状态色）。
   卡片：底色由 JS 算好的 `--lv-card-bg` 给外层信息块；显示方式 / 密度是根节点
   的 data 属性。OBS（无 data-lv-style）完全不走这些规则。
   ══════════════════════════════════════════════════════════════════════════ */

/* 标题：块头 b / 右端统计 i、分段按钮、盟约分组名、输出小标题、悬赏分段名 */
.hud.live[data-lv-style] .st-bh b,
.hud.live[data-lv-style] .st-bh i {
  font-size: calc(9px * var(--lv-fs-title));
}
.hud.live[data-lv-style] .st-bh b,
.hud.live[data-lv-style] .st-bh i,
.hud.live[data-lv-style] .st-seg-btn,
.hud.live[data-lv-style] .bond-title,
.hud.live[data-lv-style] .bd-sub,
.hud.live[data-lv-style] .bounty-group {
  -webkit-text-fill-color: color-mix(in srgb, var(--lv-fg-title, currentColor) var(--lv-op-title), transparent);
}
.hud.live[data-lv-style] .st-seg-btn {
  font-size: calc(8.5px * var(--lv-fs-title));
}
.hud.live[data-lv-style] .bond-title {
  font-size: calc(10px * var(--lv-fs-title));
}
.hud.live[data-lv-style] .bd-sub {
  font-size: calc(9px * var(--lv-fs-title));
}
.hud.live[data-lv-style] .bounty-group {
  font-size: calc(9.5px * var(--lv-fs-title));
}

/* 主数值：出现回合计数、×N、四维值、输出伤害、悬赏字形、空首领问号 */
.hud.live[data-lv-style] .count-num {
  font-size: calc(12.5px * var(--lv-fs-main));
}
.hud.live[data-lv-style] .st-count {
  font-size: calc(12px * var(--lv-fs-main));
}
.hud.live[data-lv-style] .st-stat .v {
  font-size: calc(10px * var(--lv-fs-main));
}
.hud.live[data-lv-style] .bd-dmg {
  font-size: calc(10.5px * var(--lv-fs-main));
}
.hud.live[data-lv-style] .bounty-glyph {
  font-size: calc(13px * var(--lv-fs-main));
}
.hud.live[data-lv-style] .st-boss-none {
  font-size: calc(14px * var(--lv-fs-main));
}
.hud.live[data-lv-style] .count-num,
.hud.live[data-lv-style] .st-count,
.hud.live[data-lv-style] .st-stat .v,
.hud.live[data-lv-style] .bd-dmg,
.hud.live[data-lv-style] .bounty-glyph,
.hud.live[data-lv-style] .st-boss-none {
  -webkit-text-fill-color: color-mix(in srgb, var(--lv-fg-main, currentColor) var(--lv-op-main), transparent);
}

/* 正文：名称、列表行、空态 */
.hud.live[data-lv-style] .st-name {
  font-size: calc(10px * var(--lv-fs-body));
}
.hud.live[data-lv-style] .st-boss-name {
  font-size: calc(11px * var(--lv-fs-body));
}
.hud.live[data-lv-style] .count-name {
  font-size: calc(9.5px * var(--lv-fs-body));
}
.hud.live[data-lv-style] .bd-row {
  font-size: calc(10.5px * var(--lv-fs-body));
}
.hud.live[data-lv-style] .bounty-pick {
  font-size: calc(9.5px * var(--lv-fs-body));
}
.hud.live[data-lv-style] .hud-empty,
.hud.live[data-lv-style] .hud-loading,
.hud.live[data-lv-style] .hud-error {
  font-size: calc(11px * var(--lv-fs-body));
}
.hud.live[data-lv-style] .st-name,
.hud.live[data-lv-style] .st-boss-name,
.hud.live[data-lv-style] .count-name,
.hud.live[data-lv-style] .bd-name,
.hud.live[data-lv-style] .bounty-pick,
.hud.live[data-lv-style] .hud-empty,
.hud.live[data-lv-style] .hud-loading,
.hud.live[data-lv-style] .hud-error {
  -webkit-text-fill-color: color-mix(in srgb, var(--lv-fg-body, currentColor) var(--lv-op-body), transparent);
}

/* 辅助小字：属性标签、攻击性、百分比、分母、覆盖 / 路线、盟约名、头像首字 */
.hud.live[data-lv-style] .count-num s {
  font-size: calc(9px * var(--lv-fs-aux));
}
.hud.live[data-lv-style] .st-boss-meta {
  font-size: calc(9px * var(--lv-fs-aux));
}
.hud.live[data-lv-style] .st-meta {
  font-size: calc(8px * var(--lv-fs-aux));
}
.hud.live[data-lv-style] .st-ov {
  font-size: calc(8px * var(--lv-fs-aux));
}
.hud.live[data-lv-style] .st-count-diff {
  font-size: calc(9px * var(--lv-fs-aux));
}
.hud.live[data-lv-style] .st-stat .k {
  font-size: calc(8.5px * var(--lv-fs-aux));
}
.hud.live[data-lv-style] .st-route {
  font-size: calc(8.5px * var(--lv-fs-aux));
}
.hud.live[data-lv-style] .bd-rank {
  font-size: calc(9px * var(--lv-fs-aux));
}
.hud.live[data-lv-style] .bd-pct {
  font-size: calc(9.5px * var(--lv-fs-aux));
}
.hud.live[data-lv-style] .bd-name em {
  font-size: calc(8.5px * var(--lv-fs-aux));
}
.hud.live[data-lv-style] .bd-face {
  font-size: calc(9px * var(--lv-fs-aux));
}
.hud.live[data-lv-style] .bond {
  font-size: calc(8px * var(--lv-fs-aux));
}
.hud.live[data-lv-style] .bounty-picks-h {
  font-size: calc(9.5px * var(--lv-fs-aux));
}
.hud.live[data-lv-style] .count-num s,
.hud.live[data-lv-style] .st-boss-meta,
.hud.live[data-lv-style] .st-meta,
.hud.live[data-lv-style] .st-ov,
.hud.live[data-lv-style] .st-count-diff,
.hud.live[data-lv-style] .st-stat .k,
.hud.live[data-lv-style] .st-route,
.hud.live[data-lv-style] .bd-rank,
.hud.live[data-lv-style] .bd-pct,
.hud.live[data-lv-style] .bd-name em,
.hud.live[data-lv-style] .bd-face,
.hud.live[data-lv-style] .bond,
.hud.live[data-lv-style] .bounty-picks-h {
  -webkit-text-fill-color: color-mix(in srgb, var(--lv-fg-aux, currentColor) var(--lv-op-aux), transparent);
}

/* 大字号时自动让路：默认 100% 时列数与现行版式一致（最多两列 / 四列），
   倍率变大后列宽下限超过一半（或四分之一）时自动退成一列，不把文字挤在一起。 */
.hud.live[data-lv-style] .st-bh {
  flex-wrap: wrap;
}
.hud.live[data-lv-style] .st-cards,
.hud.live[data-lv-style] .bounty-grid {
  grid-template-columns: repeat(
    auto-fit,
    minmax(max(calc(50% - 2.5px), calc(110px * var(--lv-fs-body))), 1fr)
  );
}
.hud.live[data-lv-style] .bond-items {
  /* 固定格宽 + 固定可调间隔：一行放得下几个放几个，放不下就换行；末行左对齐留空 */
  display: flex;
  flex-wrap: wrap;
  align-content: flex-start;
  justify-content: flex-start;
  gap: var(--lv-bond-gap, 3px);
}
.hud.live[data-lv-style] .bond {
  flex: 0 0 calc(32px * var(--lv-fs-aux, 1));
  width: calc(32px * var(--lv-fs-aux, 1));
  min-width: 0;
}
.hud.live[data-lv-style] .st-stats {
  grid-template-columns: repeat(
    auto-fit,
    minmax(max(calc(50% - 3px), calc(46px * var(--lv-fs-main))), 1fr)
  );
}
.hud.live[data-lv-style] .st-boss-stats {
  grid-template-columns: repeat(
    auto-fit,
    minmax(max(calc(25% - 4.5px), calc(48px * var(--lv-fs-main))), 1fr)
  );
}
.hud.live[data-lv-style] .st-bosses.two .st-boss-stats {
  grid-template-columns: repeat(
    auto-fit,
    minmax(max(calc(50% - 3px), calc(46px * var(--lv-fs-main))), 1fr)
  );
}

/* 卡片显示方式：薄底 = 自选底色（--lv-card-bg），外层信息块统一用它；
   线框 = 各层卡片去底色、留描边（外层提亮一档）；无底 = 底色与卡片描边都透明。
   内嵌小卡 / 状态色 / 分隔线不动。 */
.hud.live[data-lv-style="filled"] .st-block,
.hud.live[data-lv-style="filled"] .hud-bonds,
.hud.live[data-lv-style="filled"] .hud-bounty {
  background: var(--lv-card-bg);
}
.hud.live[data-lv-style="outline"] .st-block,
.hud.live[data-lv-style="outline"] .hud-bonds,
.hud.live[data-lv-style="outline"] .hud-bounty,
.hud.live[data-lv-style="outline"] .st-card,
.hud.live[data-lv-style="outline"] .st-boss,
.hud.live[data-lv-style="outline"] .bounty-card {
  background: transparent;
}
.hud.live[data-lv-style="outline"] .st-block,
.hud.live[data-lv-style="outline"] .hud-bonds,
.hud.live[data-lv-style="outline"] .hud-bounty {
  border-color: rgba(234, 230, 218, 0.42);
}
.hud.live[data-lv-style="bare"] .st-block,
.hud.live[data-lv-style="bare"] .hud-bonds,
.hud.live[data-lv-style="bare"] .hud-bounty,
.hud.live[data-lv-style="bare"] .st-card,
.hud.live[data-lv-style="bare"] .st-boss,
.hud.live[data-lv-style="bare"] .bounty-card {
  background: transparent;
  border-color: transparent;
}
</style>
