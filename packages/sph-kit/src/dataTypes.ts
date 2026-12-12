// 派生 JSON 的类型定义（public/data/*.json）。

export interface OperatorEntry {
  id: string;
  name: string;
  appellation: string;
  position: string;
  rarity: number;
  profession: string;
  subProfessionId: string;
}

export interface OperatorRosterFile {
  professionMap: Record<string, string>;
  subProfessionMap: Record<string, string>;
  positionMap: Record<string, string>;
  count: number;
  operators: OperatorEntry[];
}

/**
 * 「干员图鉴」详情页左侧那张图的**索引**（入库），两种图共用同一个结构：
 *
 * - 立绘 `public/data/operator_chararts.json`，图在 `public/charart/`
 *   （由 `scripts/gen_operator_chararts.py` 从客户端 `chararts/` 生成，最长边 900）；
 * - 半身像 `public/data/operator_portraits.json`，图在 `public/portrait/`
 *   （由 `scripts/gen_operator_portraits.py` 从客户端 `char_portrait_*.ab` 生成，原生 180×360）。
 *
 * 图片本身不入库，所以**有没有图以索引为准**，不靠 404 探测：`operators` 里没有这个 charId
 * = 这名干员没有这种图（客户端里就没有，不是缺图）。值是「精英化阶段 → 文件名」，
 * 同一张图被多个阶段共用时指向同一个文件（精0/精1 天然共用，精1 只有阿米娅例外）。
 */
export interface OperatorArtIndexFile {
  dir: string;
  ext: string;
  maxSide: number;
  quality: number;
  count: number;
  /** 有图的干员数 */
  withArt: number;
  /** 没有这种图的干员 id（客户端里没有 `_1` / `_2`，如未实装的 char_4xxx） */
  missing: string[];
  operators: Record<string, Record<string, string>>;
}

export interface Bond {
  bondId: string;
  name: string;
  /** 图标精灵名，等于 `icon_<bondId>`；资源在 assets/art/autochess-ui/（纯白掩码，颜色由游戏运行时染色） */
  iconId: string;
  identifier: number;
  activeCount: number;
  activeCondition: string;
  /** 激活条件的模板 id，如 count_threshold_upward */
  activeConditionTemplate: string;
  activeParamList: string[];
  /** 生效范围：BATTLE / ALL / MANI */
  activeType: string;
  effectId: string;
  effectName: string;
  weight: number;
  isActiveInDeck: boolean;
  /** 未激活盟约上限；本期 23 个盟约全为 -1（未启用） */
  maxInactiveBondCount: number;
  noStack: boolean;
  desc: string;
  effectDesc: string;
  descParamBaseList: string[];
  descParamPerStackList: string[];
  /** 与上面两项同序的数值上限（0 = 不设上限，如概率 100%、减速 60%） */
  descParamMaxList?: number[];
  /** 与上面两项同序的格式串（`0%` / `0.0%` / `0` / `0.0`），决定要不要 ×100 */
  descParamFormats?: string[];
  /** 阶段阈值口径：PEOPLE_COUNT = 按在场人数，STACK_COUNT = 按层数 */
  phaseType?: string | null;
  /** 阶段阈值，如 [3, 6]（3 人激活 / 6 人进阶）或 [0, 40]（0 层 / 40 层） */
  phaseCounts?: number[];
  baseParams: Record<string, number>;
  perStackParams: Record<string, number>;
  chessIdList: string[];
}

export interface BondsFile {
  activityId: string;
  seasonName: string;
  count: number;
  bonds: Bond[];
}

/**
 * 开局**策略**（`public/data/autochess_bands.json`，61 条；ADR-0047 起 HUD 消费）。
 *
 * 游戏里叫「开局策略」，内存里就是 `StaticScenePlayerData.bandId`（`band_xxx`）——
 * 「对局记录」块拿它把每个玩家选的那条策略翻成中文名与血量。
 */
export interface Band {
  bandId: string;
  bandName: string;
  /** 策略卡面图标名（`icon_wang` / `icon_ducklord` …）；文件在 `public/ui/autochess/band/<id>.png`，
   *  历史条目用它替代「我的策略 XX」文字（ADR-0114），缺图退首字。 */
  bandIconId: string;
  unlockDesc: string;
  effectId: string;
  effectName: string;
  /** 效果正文（带 `【众志合一】\\n被动效果：…` 这种换行标记） */
  effectDesc: string;
  bandDesc: string;
  /** 开局总生命（20~40，多数 23~26） */
  totalHp: number;
  victorCount: number;
  bandRewardModulus: number;
  modeTypeList: string[] | null;
  sortId: number;
  buffs: { key: string; blackboard: unknown[] }[];
}

export interface BandsFile {
  kind: string;
  activityId: string;
  seasonName: string;
  source: string;
  count: number;
  bands: Band[];
}

/**
 * 一条**策略效果**（`public/data/autochess_band_effects.json`，
 * `scripts/extract_autochess.py --kind band_effects`）。
 *
 * 为什么要有它：`RunTimeScenePlayerData.skillStatus.skillId` 存的是**效果 id**（`aceffect_band*`），
 * 本季 73 条里 61 条正好是 61 个策略自己的效果，另外 12 条是独立的 `BAND_SKILL`
 * （例如 `aceffect_band_112` =「不稳定要素」）——「追随者们」抽到它们时屏上是这个名字，
 * 但 `autochess_bands.json` 里没有对应策略，只查那张表就只能显示裸 id（2026-11-28 23:13 实机）。
 */
export interface BandEffect {
  effectId: string;
  /** `BAND_SKILL`（本季 73 条全是这个） */
  effectType: string | null;
  /** 屏上那个名字，例如「不稳定要素」「电气化！」 */
  effectName: string | null;
  effectDesc: string | null;
  /** 能对上「可选中策略」的就是它的 id；独立 `BAND_SKILL` 是 `null` */
  bandId: string | null;
}

export interface BandEffectsFile {
  kind: string;
  activityId: string;
  seasonName: string;
  source: string;
  /** 效果条数（本季 73） */
  count: number;
  /** 其中能对上可选中策略的条数（本季 61） */
  bandCount: number;
  effects: BandEffect[];
}

/** 手维护的「地面敌人不可通行格」（`public/data/map_obstacles.json`，见 `docs/research/地图_调研与落地.md` §7.3）。 */
export interface MapObstacleCell {
  /** 地图数组坐标（= 网格地图上的显示行号，0 = 最上面一行） */
  row: number;
  /** 地图数组坐标（= 网格地图上的显示列号，0 = 最左一列） */
  col: number;
  /** 只给人看的备注 */
  note?: string;
}

export interface MapObstaclesFile {
  _note?: string;
  /** 地形 key（与 `STAGE_IMAGE_MAP` / `STAGE_ALIAS_MAP` 同一套，如 `盟约 M04`）→ 障碍格 */
  obstacles: Record<string, MapObstacleCell[]>;
}

/**
 * 书写系统表（`public/data/script_chars.json`，**生成物**：`scripts/gen_script_chars.mjs`）。
 *
 * 它回答一个问题：**某个字在某个区服的界面上可不可能出现**。三个集合都取自 OpenCC 的两张官方表
 * （判据是表里的 identity，见 `docs/adr/0021`）：
 *   - `kana` 假名：国服 / 台服界面上不可能出现；
 *   - `simplifiedOnly` 纯简体：台服界面上不可能出现（`萨 → 薩`）；
 *   - `traditionalOnly` 纯繁体：国服界面上不可能出现（`敵 → 敌`）——但**国服语料用过的不算**
 *     （`gameTextChars`，实测 `峯`（峯驰物流）就是这种情况）；
 *   - `gameTextChars` 国服自己的文本用过的字（对国服是「不予屏蔽」的证据，不是「不许出现」）。
 *
 * 偏旁两面都合法的字（里 / 台 / 干 / 面 / 云 / 后 …）**不在**这两个集合里 —— OpenCC 自己带着
 * identity，于是台服的「公里」不会被改写成「公裡」。
 */
export interface ScriptCharsFile {
  _note?: string;
  rule?: string;
  kana: string;
  simplifiedOnly: string;
  traditionalOnly: string;
  gameTextChars: string;
  source?: Record<string, { url: string; sha256: string }>;
}

export interface EnemyType {
  type: string;
  sortId: number;
  name: string;
  description: string;
  icon: string;
  typeIdentifier: number;
  involveRandom: boolean;
}

/**
 * 首领行（本期 `bossInfoDict`）。
 *
 * 本季只给**各模式的本局生命**：`bloodDataDict[modeId]`（标准 1 : 险境 3.33 : 绝境 8.33 : 终极 13.89，
 * 单人 20 档另有自己的一条阶梯）。上一季的 `bloodPoint*` 四个字段本季已不存在 —— 旧代码按那四个字段
 * 读会全是 `undefined`（图鉴「领袖」表那四列因此一直显示 `—`，本次一并修掉）。
 */
export interface Boss {
  bossId: string;
  sortId: number;
  weight: number;
  /** 模式 id → 本局生命（`mode_multi_funny` / `mode_multi_abyss` / `mode_single_1` …） */
  bloodDataDict: Record<string, number>;
  isHidingBoss: boolean;
}

// 本期 bossInfoDict 只有各难度生命；bossId 对应的具体敌人取自全局
// autoChessData.bossInfoDict：enemyId = 对局实际出场单位，handbookEnemyId = 图鉴条目。
export interface BossEnemyRef {
  enemyId: string;
  handbookEnemyId: string;
}

// 特训敌人随机层：7 类特训敌人，每局随机选 3 种（specialEnemyNum），
// 每回合按 randomWeight 抽一个特训敌人 + 其伴随普通/精英敌人。
export interface SpecialEnemyRandomType {
  count: number;
  weight: number;
}

export interface SpecialEnemyInfo {
  type: string;
  specialEnemyKey: string;
  randomWeight: number;
  isInFirstHalf: boolean;
  attachedNormalEnemyKeys: string[];
  attachedEliteEnemyKeys: string[];
}

export interface ConstEnemyFactors {
  enemyMaxHpFactor: number;
  enemyAtkFactor: number;
  enemyDefFactor: number;
  enemyMagicResistanceFactor: number;
  maxLevelCnt: number;
  specialEnemyNum: number;
  /** 战力换算出的只数夹取下界（`constData.minReplacedEnemyCount`，定案 §3） */
  minReplacedEnemyCount: number;
  /** 战力换算出的只数夹取上界（`constData.maxReplacedEnemyCount`，定案 §3） */
  maxReplacedEnemyCount: number;
}

export interface AutochessEnemiesFile {
  difficultyFactorInfo: Record<string, number>;
  modeFactorInfo: Record<string, number>;
  enemyTypeDatas: Record<string, EnemyType>;
  enemyInfoDict: Record<string, string[]>;
  bossInfoDict: Record<string, Boss>;
  bossEnemyMap: Record<string, BossEnemyRef>;
  specialEnemyRandomTypeDict: Record<string, SpecialEnemyRandomType>;
  specialEnemyInfoDict: Record<string, SpecialEnemyInfo>;
  constEnemyFactors: ConstEnemyFactors;
  /**
   * 敌人 key → `enemyBattleEffectivenessFactor`（有效战力的**除数**：越小单只算得越强）。
   * 覆盖 324 个 key，六种模板 enemy 也都在里面（定案 §2）。
   */
  enemyBattleEffectivenessFactor: Record<string, number>;
}

/**
 * 一条悬赏 / 战术特训**发牌载荷**（`scripts/extract_autochess.py --kind bounties`）。
 *
 * `desc` 是**卡面上那句话**逐字（`effectDesc` 去掉富文本标记）。135 条两两不同，所以 HUD 认
 * 「悬赏决策」这一屏时拿整句对拍，而不是先抠名字（那种小字 OCR 会掉字，见 `docs/adr/0040`）。
 */
export interface BountyEntry {
  /** 载荷键（`enemyeffect_17_7` / `enemyInitial_1`）；HUD 只记它，其余都由数据派生 */
  key: string;
  /** 卡标题（`悬赏·特异III` / `碎骨·悬赏`） */
  title: string;
  /** `bounty` = 悬赏决策里的目标；`training` = 同一张表里的战术特训（完美作战）那一族 */
  kind: "bounty" | "training";
  /** 卡面那句话（`effectDesc` 去掉 `<@ba.vup>` 之类标记） */
  desc: string;
  /** 卡面里那只怪的名字（描述里「添加1只X」的 X） */
  enemyName: string;
  /** `enemy_database` 的 key（机动 / 图鉴对着它查） */
  enemyId: string;
  /** 击倒给多少资金（`effectBuffInfoDataDict` 的 `coin`） */
  coin: number;
  /** 加几场（1 = 下一场；2 = 接下来两场；99 = 已下线的「多轮悬赏」遗留） */
  round: number;
  /** 加几只 */
  count: number;
  /**
   * 拿钱方式：`add_enemy_kill_gain_coin` / `add_enemy_selfbattle_win_gain_coin` /
   * `next_battle_add_enemy_win_gain_coin`（界面文案里也写着，这里留作口径）
   */
  effect: string;
  /** 官方标价（`effectInfoDataDict.enemyPrice`） */
  enemyPrice: number;
}

export interface AutochessBountiesFile {
  kind: string;
  activityId: string;
  seasonName: string;
  source: string;
  /** 载荷条数（本季 135） */
  count: number;
  /** 这些载荷一共涉及多少只不同的敌人（本季 117） */
  distinctEnemies: number;
  entries: BountyEntry[];
}

/**
 * 机变「选卡档」的**档位**（`effectChoiceInfoDict` 95 条，ADR-0068）。
 *
 * `302.specialPreparation.spId` 就是这里的 `key`：`hardbuff_select_1` = 战术决策、
 * `bounty_hunter_9` = 悬赏决策、`equip_free_2` = 道具补给、`artifact_paid_3` = 机密商店、
 * `skill_change_1` = 更换指令。悬赏那一档本来只有「悬赏」两个字可用，现在能说出档名。
 */
export interface ChoiceInfoEntry {
  key: string;
  /** 档名（`战术决策` / `道具补给` / `机密商店` …） */
  name: string;
  /** 档的一句话（`进行协同调整，做好迎战准备。`） */
  desc: string;
  /** `BUFF_SELECT` / `BOUNTY_HUNT` / `EQUIP_FREE` / `SKILL_CHANGE` … */
  choiceType: string | null;
  effectType: string | null;
  /** `ROBIN`（各选各的）等 */
  selectionType: string | null;
}

/**
 * 机变「选卡档」里**非悬赏**的选项（`effectInfoDataDict` 的非敌人族，本季 31 条 = `allybuff_select_*`）。
 *
 * 卡名 = `effectName`（列装 / 艾雅法拉的盟誓 / 伊比利亚驰援…），正文 = `effectDesc`（卡面那句话）。
 * 悬赏那一族的选项（`enemyeffect_*`）在 `autochess_bounties.json`；装备 / 法术那一档的选项是
 * 棋子（`chess_item_*`），名字在 `autochess_chesses.json` 的 `trapChesses` —— 都不在这里重复。
 */
export interface ChoiceEffectEntry {
  key: string;
  /** 卡名（`effectName`） */
  name: string;
  /** 卡面正文（`effectDesc` 去掉富文本标记） */
  desc: string;
  /** 客户端图标名（`icon_team_buff` / `icon_player_buff`）；HUD 没解这套图，目前只留档 */
  icon: string | null;
  effectType: string | null;
  /** 效果族（`global_special_choice_gain_equip` 这种） */
  effect: string;
  enemyId: string | null;
  coin: number | null;
  round: number | null;
  count: number | null;
}

export interface AutochessChoiceEffectsFile {
  kind: string;
  activityId: string;
  seasonName: string;
  source: string;
  choiceCount: number;
  effectCount: number;
  choices: ChoiceInfoEntry[];
  effects: ChoiceEffectEntry[];
}

/** enemy_database 的 talentBlackboard / skill.blackboard 条目（key/value 机器黑板参数）。 */export interface EnemyBlackboardEntry {
  key?: string | null;
  value?: number | string | boolean | null;
  valueStr?: string | null;
}

/** enemy_database 的 enemyData.skills 技能定义。 */
export interface EnemySkill {
  prefabKey?: string | number | null;
  priority?: number;
  cooldown?: number;
  initCooldown?: number;
  spCost?: number;
  blackboard?: EnemyBlackboardEntry[] | null;
}

/**
 * 图鉴能力的排版格式（来自 `abilityList[].textFormat`）：
 * `NORMAL` 能力条目（前导「·」）、`SILENCE` 被静默的能力（前导「×」）、`TITLE` 分组小标题。
 */
export type EnemyAbilityFormat = "NORMAL" | "SILENCE" | "TITLE" | string;

export interface EnemyAbility {
  text: string;
  format: EnemyAbilityFormat;
}

/**
 * 异常抗性字段名（与 `scripts/extract_enemies.py` 的 `IMMUNITY_FIELDS` 一一对应，
 * 中文名见 `src/enemyModel.ts` 的 `IMMUNITY_LABEL`）。
 */
export type EnemyImmunity =
  | "stunImmune"
  | "silenceImmune"
  | "sleepImmune"
  | "frozenImmune"
  | "levitateImmune"
  | "disarmedCombatImmune"
  | "fearedImmune"
  | "palsyImmune"
  | "attractImmune"
  | "teleportImmune"
  | "groundBoundImmune";

/**
 * 一个「级别」的敌人数据（= enemy_database 里的一条记录）。
 *
 * ⚠️ 级别 1/2 的记录只覆盖发生变化的字段，**其余字段已由抽取脚本从级别 0 继承**
 * （见 `scripts/extract_enemies.py::extract_level`），所以这里每个字段都是「该级别实际生效的值」，
 * 前端不需要再做任何回落。
 */
export interface EnemyLevel {
  level: number;
  name: string;
  /** NORMAL / ELITE / BOSS */
  levelType: string;
  /** 种类（raceData 的 id，如 `infection`）；无 tag 的机关/召唤物为 null */
  race: string | null;
  /** 战斗内描述（与敌人顶部的图鉴描述不同源） */
  desc: string;
  /** MELEE / RANGED / ALL / NONE / ""（数据未定义） */
  applyWay: string;
  /** WALK / FLY / ""（数据未定义） */
  motion: string;
  maxHp: number;
  atk: number;
  def: number;
  magicResistance: number;
  /** 攻击半径；≤0 表示无（PRTS 显示「—」） */
  rangeRadius: number;
  viewRadius: number;
  /** 重量 */
  massLevel: number;
  moveSpeed: number;
  /** 攻击间隔（秒） */
  baseAttackTime: number;
  hpRecoveryPerSec: number;
  /** 元素抗性 */
  epResistance: number;
  /** 损伤抵抗 */
  epDamageResistance: number;
  /** 基础嘲讽等级 */
  tauntLevel: number;
  /** 目标价值（漏怪时扣的生命） */
  lifePointReduce: number;
  immunities: EnemyImmunity[];
  /** 敌人「天赋」= enemy_database talentBlackboard，无则缺省 */
  talents?: EnemyBlackboardEntry[];
  /** 敌人「技能」= enemy_database skills，无则缺省 */
  skills?: EnemySkill[];
}

/**
 * 一个「相关敌人」（= 游戏 `enemy_handbook_table` 的 `linkEnemies`，PRTS 敌人页的「相关敌人」行）。
 *
 * 这份关系是**有向**的（A 指向 B 不代表 B 指向 A），所以照抄原样、不做对称化。
 * `inHandbook` 为 false 时该目标不在图鉴里（4 个只在 `enemy_database` 里的集成战略敌人 +
 * 2 个改名前的旧 id），此时只显示名称、前端不提供跳转。
 */
export interface EnemyLinkRef {
  id: string;
  name: string;
  inHandbook: boolean;
}

/** 全量敌人图鉴条目（「敌人图鉴」页 / 「敌人」页 / 「地图」页共用）。 */
export interface EnemyDetail {
  id: string;
  index: string;
  sortId: number;
  name: string;
  /** NORMAL / ELITE / BOSS（与图鉴一致；级别表里的地位取 `levels[].levelType`） */
  levelType: string;
  /** 伤害类型：PHYSIC / MAGIC / NO_DAMAGE / HEAL，可多值 */
  damageType: string[];
  /** 图鉴描述（顶部信息框用；每级描述在 `levels[].desc`） */
  desc: string;
  abilities: EnemyAbility[];
  /** 不在游戏内图鉴里（未实装 / 机关类），详情里标注为「图鉴外」 */
  hidden: boolean;
  /** 相关敌人（424/1818 条有；其余为空数组） */
  linkEnemies: EnemyLinkRef[];
  /** 按级别号升序；每敌 1~3 条 */
  levels: EnemyLevel[];
}

export interface EnemiesFile {
  count: number;
  /** 种类 id → 中文名；**键序 = 游戏 raceData 的 sortId 顺序**（前端直接按序遍历） */
  races: Record<string, string>;
  enemies: Record<string, EnemyDetail>;
}

/**
 * 一个「推出单元」——敌人可能首次露面的那个单元：活动 / 主线章节 / 剿灭 / 危机合约 /
 * 保全派驻 / 集成战略 / 生息演算 / 资源本 / 教程 / 干员密录。
 *
 * 来自 `public/data/enemy_origins.json`（`scripts/extract_enemy_origins.py`），
 * 口径见 `docs/adr/0023`。**它的日期有三种成色**，前端必须分开渲染（见 `src/enemyOrigin.ts`）：
 *   `exact` + `ts`            推出时刻就是 `ts`（活动 / 常驻玩法）
 *   `!exact` + `ts`/`tsHi`    主线章节没有开启时间，这是用相邻有时间戳的集合**夹出来的区间**
 *   `ts === null`             数据里没有任何时间源（后期剿灭地图、资源本、教程、干员密录）
 * `prelaunch` 表示 `ts` 是测试期残留（早于公测）→ 显示「开服同期」而不是那个日期。
 */
export interface EnemyOriginUnit {
  id: string;
  /** mainline / act / campaign / crisis / tower / roguelike / sandbox / weekly / guide / memory / other */
  kind: string;
  name: string;
  ts: number | null;
  tsHi: number | null;
  exact: boolean;
  prelaunch: boolean;
}

export interface EnemyOriginsFile {
  /** 有登场记录的敌人数（图鉴里没有任何关卡使用的那几十条、以及只登场于无时间单元的那几条都不在其中） */
  count: number;
  source: Record<string, string>;
  /** 按推出序排好的单元表；`enemies[].units` 是它的小标 */
  units: EnemyOriginUnit[];
  enemies: Record<string, { first: number; units: number[] }>;
  /**
   * 出场过、但只在**没有时间信息**的单元里（保全派驻训练场 / 后期剿灭地图 / 资源收集 / 教程 / 干员密录）
   * 的敌人 —— 这些单元不落盘，所以它们既没有 `enemies` 记录，也不该被说成「没有任何关卡使用过它」。
   */
  undatedOnly: string[];
}

/** 首领行：本期 bossInfoDict + 全局 bossEnemyMap 对应的图鉴敌人。 */
export interface BossView extends Boss {
  enemy: EnemyDetail;
}

/**
 * 一枚棋子的**基础值** = 该等阶·态下固定的养成状态（游戏数据 `charChessDataDict[].status`）。
 * 模式内干员的练度**不由玩家决定**：等阶（Ⅰ~Ⅵ）与态（初始/精锐）定下来，这四项就定下来了。
 */
export interface ChessStatus {
  /** PHASE_0 / PHASE_1 / PHASE_2 */
  evolvePhase: string;
  charLevel: number;
  /** **技能 Rank 号**（4 = R4，7 = R7），**不是** 0 基下标：用来查 `skills` 的档位时要减 1 */
  skillLevel: number;
  /** 信赖点（本季全库恒为 0） */
  favorPoint: number;
  /** 模组等级（Stg.），0 = 未升级（无属性加成）；本季只有 0 / 1 / 3 三种 */
  equipLevel: number;
}

/**
 * 一枚干员棋子（`charChessDataDict` 的一条）。
 *
 * 一名干员在本季可能有**多个等阶**的棋子（全库 8 名：等阶相邻的两阶各有初始 + 精锐，如锡人 Ⅰ/Ⅱ），
 * 其余 113 名只有 1 个等阶 × 2 态。「态」= 初始（`isGolden: false`）/ 精锐（`isGolden: true`，
 * 集齐 3 名同名干员合成，`upgradeNum = 3`）。
 */
export interface CharChess {
  chessId: string;
  /**
   * 游戏内的数字 id（`chessIdentifier`）。
   *
   * 首领战的「对领袖伤害排行」只给整数（`AutoChessBossDamageDataItemModel.chessId`），
   * 靠它才能对回棋子 / 干员（ADR-0116）。老产物没有这一格 → `null`。
   */
  identifier?: number | null;
  /** 等阶 1~6（与 `chessLevel` 恒等；来源是棋子 id 里的段号 `chess_char_<阶>_<序号>_<态>`） */
  tier: number;
  isGolden: boolean;
  /** 自选（DIY）棋子没有对应干员：`charId` / `charName` 为 null（本季 8 枚），前端不渲染干员面板 */
  charId: string | null;
  charName: string | null;
  status: ChessStatus;
  /** 精锐态为 null（它自己就是升级目标）；初始态指向本等阶的精锐棋子 */
  upgradeChessId: string | null;
  /** 升到精锐态需要的同名干员数（初始 3、精锐 0） */
  upgradeNum: number;
  bondIds: string[];
  bondNames: string[];
  /**
   * 该棋子的**卫戍特质**（`garrisonDataDict` 的 id），每枚 1~4 条；只有 DIY 棋子为空。
   *
   * 注意：**多条可能是同一句话的副本**——「一句话同时覆盖多个盟约」时游戏会拆成多条记录
   * （维娜·维多利亚的 `victoriaShip` / `miraShip` 两条即如此），展示侧按同文合并，
   * 见 `src/chessModel.ts::garrisonMergeKey`。
   */
  garrisonIds: string[];
  /** PRESET（预设）/ NORMAL（常规）/ DIY（自选） */
  chessType: string;
  defaultUniEquipId: string | null;
  /** 商店价目表的排序号（1~25） */
  shopLevelSortId: number | null;
  /** true = 不在商店里出售（本季 34 枚，靠盟约/事件/奖励获得） */
  isHidden: boolean | null;
  isDiy: boolean;
  /** 该棋子默认带的技能在 `operator_stats.skillIds` 里的 **0 基下标** */
  defaultSkillIndex: number | null;
  /** 未持有该干员时用来补位的「原型干员」；`backupCharId === charId` 表示不用补位 */
  backupCharId: string | null;
  backupCharName: string | null;
  /** 补位干员的潜能档（本季 262 枚为 0，4 枚为 1） */
  backupCharPotRank: number | null;
}

export interface ChessesFile {
  kind: string;
  activityId: string;
  seasonName: string | null;
  source: string;
  charChessCount: number;
  trapChessCount: number;
  charChesses: CharChess[];
  /** 装置 / 法术棋子（115 枚）。没有干员面板，「棋子」页不列，见 `docs/adr/0015` */
  trapChesses: TrapChess[];
}

/** 装置 / 法术棋子（`trapChessDataDict`）。只有模式内字段，没有干员养成数值。 */
export interface TrapChess {
  chessId: string;
  tier: number | null;
  itemType: string | null;
  identifier: number | null;
  isGolden: boolean | null;
  charId: string | null;
  charName: string | null;
  purchasePrice: number | null;
  status: ChessStatus | null;
  upgradeChessId: string | null;
  upgradeNum: number | null;
  trapDuration: number | null;
  effectId: string | null;
  giveBondId: string | null;
  giveBondName: string | null;
  givePowerId: string | null;
  canGiveBond: boolean | null;
  itemLevel: number | null;
  hideInShop: boolean | null;
  shopLevelSortId: number | null;
}

/**
 * 一条**卫戍特质**（游戏数据 `garrisonDataDict` 的一条，棋子靠 `garrisonIds` 引用它）。
 *
 * 这是「干员在模式内的被动」，与干员的**干员特性**（`character_table[].description`，按子职业的
 * 常态被动）是两回事：卫戍特质只在卫戍协议里生效，触发时机写在正文开头的尖括号里
 * （`<获得时>` / `<战斗中>` / `<休整期结束时>` …，320 条里 260 条有），拆法见
 * `src/chessModel.ts::parseGarrisonDesc`。
 */
export interface GarrisonEntry {
  garrisonId: string;
  /** 特质正文（`<@...>` / `</>` 富文本标记已被抽取脚本清掉，触发时机标记保留） */
  garrisonDesc: string;
  /** 时机代码：IN_BATTLE / SERVER_GAIN / SERVER_PREP_START / SERVER_PREP_FIN / SERVER_CHESS_SOLD / SERVER_PRICE / SERVER_REFRESH_SHOP */
  eventType: string;
  /** 时机中文名：作战能力 / 整备能力 / 持续叠加 / 单次叠加 / 特异化 / 叠加 */
  eventTypeDesc: string;
  eventTypeIcon: string;
  eventTypeSmallIcon: string;
  /** GAIN_BUFF / SERVER_ADD_BOND / SERVER_ADD_BOND_CHESS_ALL / … */
  effectType: string;
  /** 本季 320 条全为 0（预留字段） */
  charLevel: number;
  battleRuneKey: string;
  blackboard: EnemyBlackboardEntry[];
}

export interface GarrisonsFile {
  kind: string;
  activityId: string;
  seasonName: string | null;
  source: string;
  count: number;
  garrisons: GarrisonEntry[];
}

export interface TileDef {
  tileKey: string;
  heightType: string;
  buildableType: string;
  passableMask: string;
}

export interface RoutePoint {
  row: number;
  col: number;
}

// 抽取脚本已把 checkpoint 展平为 {type, time?, row, col}（旧产物只有 {row,col}，
// 更旧的原始数据可能仍嵌套 position，读取时兼容两者）。`type` 是**行为**不是位置：
// MOVE / PATROL_MOVE / WAIT_FOR_SECONDS / DISAPPEAR / APPEAR_AT_POS，
// 语义与渲染见 `src/mapModel.ts::routeLegs` 与 `docs/research/地图_出怪与模式解析.md` §3.5。
export interface RawCheckpoint {
  type?: string;
  time?: number;
  row?: number;
  col?: number;
  position?: RoutePoint;
}

export interface Route {
  motionMode: string;
  start: RoutePoint;
  end: RoutePoint;
  checkpoints: RawCheckpoint[];
}

export interface Spawn {
  enemy: string;
  count: number;
  routeIndex: number;
  interval: number;
  preDelay: number;
  /** 来源：wave = 回合固定排期（随机层替换对象）；branch = 战斗中条件触发（如 boss 召唤/逃跑分支）。 */
  src?: "wave" | "branch";
  /** src == "branch" 时的分支名（如 boss_summon_enemy）。 */
  branch?: string;
}

export interface LevelSummary {
  levelId: string;
  folder: string;
  mapRows: number;
  mapCols: number;
  map: number[][];
  tiles: TileDef[];
  routeCount: number;
  routes: Route[];
  extraRoutes: Route[];
  spawns: Spawn[];
}

export interface RoundRef {
  bossId: string | null;
  levelId: string;
  isSpPrepare: boolean;
}

// battleData：模式 key → 回合序号（字符串）→ 关卡引用数组。
export interface BattleData {
  [mode: string]: Record<string, RoundRef[]>;
}

export interface LevelsFile {
  levelCount: number;
  levels: LevelSummary[];
  battleData?: BattleData;
}

/** 特训敌人随机池成员的「地面/飞行」机动分类（scripts/gen_enemy_motion.mjs 生成）。 */
export interface EnemyMotionEntry {
  motion: "WALK" | "FLY" | null;
  /** 判定依据：round=本季回合关出场 / stage=其余关卡 / base=去尾号的基础 key / type-majority=类型多数派。 */
  source?: "round" | "stage" | "base" | "type-majority";
  origin?: string;
  fallbackBase?: string;
  type?: string;
}

export interface EnemyMotionFile {
  kind: string;
  activityId: string;
  seasonName?: string;
  count: number;
  scope?: string;
  scannedLevelFiles?: number;
  entries: Record<string, EnemyMotionEntry>;
}

// ---------------------------------------------------------------------------
// 卫戍协议 · 实机战场图（scripts/gen_autochess_stage_images.py 生成，另见 ADR-0037 §6c）
// ---------------------------------------------------------------------------

/** 一个战场（`#NN`）里的一个「场地」：常规（回合 1–13）/ 最终领袖（14–15）/ 联防（联机专用）。 */
export interface AutochessStageField {
  /** 1 = 常规场地、2 = 联防场地、3 = 最终领袖场地 */
  index: number;
  kind: string;
  /** 这一场地用在哪几回合（人读的，如「回合 1–13」） */
  rounds: string;
  /** `public/stage-act3/` 下的文件名（910×512 WebP） */
  file: string;
  // ⚠️ 这里**没有** `corners`：本工具不做出厂标定（2026-11-21 用户纠正：「不是所有地图标定都
  //    一致啊，还是需要重新手动逐张标定」）。每张场地的四角都存在用户配置
  //    `config.act3StageCalibrations[<地形>-<场地>]` 里，键由 `hudModel.stageCalibrationKey` 拼
  //    （示例 `m09-1`；设置里那行「已标 / 未标」读数已随设置态删除，见 ADR-0037 §14）。
}

/** 一张战场（`#01`~`#12`，对应地形棋盘 `m01`~`m12`；`m07`/`m08` 本季不存在）。 */
export interface AutochessStageBattlefield {
  no: string;
  terrainId: string;
  label: string;
  fields: AutochessStageField[];
}

/** `public/data/autochess_stage_images.json`：HUD 详情卡叠路线用的实机底图清单。 */
export interface AutochessStageImagesFile {
  kind: string;
  season: string;
  seasonName?: string;
  /** 来源页（PRTS 战场一览） */
  source: string;
  width: number;
  height: number;
  note?: string;
  battlefields: AutochessStageBattlefield[];
}

/**
 * 一张战场「常规场地」的灰度签名（`scripts/gen_autochess_stage_images.py --signatures` 生成）。
 *
 * 为什么要有它：本局页右上角那张「本局地图」和实机战场图是**同一张渲染**，所以缩到 32×18 的
 * 灰度骨架就能认出是哪张战场（ADR-0038）。运行时 Rust 用同一套整数边界把面板也缩成 32×18，
 * 前端只做归一化互相关 —— 抽样口径必须两边一致（见生成脚本与 `ocr/map.rs` 的注释）。
 */
export interface AutochessStageSignature {
  no: string;
  terrainId: string;
  /** `public/stage-act3/` 下的文件名（取的是常规场地那张） */
  file: string;
  /** `rows×cols` 行优先、0~1 的平均亮度 */
  gray: number[];
}

/** `public/data/autochess_stage_signatures.json`：判「本局是哪张战场」用的签名表。 */
export interface AutochessStageSignaturesFile {
  kind: string;
  season: string;
  source: string;
  cols: number;
  rows: number;
  note?: string;
  battlefields: AutochessStageSignature[];
}

// ---------------------------------------------------------------------------
// 干员数值 / 技能 / 模组 / 攻击范围（scripts/extract_operator_stats.py 生成）
// ---------------------------------------------------------------------------

/** 属性帧里保留的数值字段（与 extract_operator_stats.py 的 FRAME_FIELDS 一致）。 */
export interface AttributeFrame {
  maxHp: number;
  atk: number;
  def: number;
  magicResistance: number;
  cost: number;
  blockCnt: number;
  attackSpeed: number;
  baseAttackTime: number;
  respawnTime: number;
}

export type FrameField = keyof AttributeFrame;

export interface OperatorPhase {
  rangeId: string;
  maxLevel: number;
  /** 固定 2 帧：Lv1 与 maxLevel */
  frames: AttributeFrame[];
}

/** 潜能条目：BUFF 类带 mods（属性修正），CUSTOM 类只有描述（如「第一天赋效果增强」）。 */
export interface PotentialRank {
  type: "BUFF" | "CUSTOM" | string;
  description: string;
  mods?: Partial<Record<FrameField, number>>;
}

export interface TalentCandidate {
  /** "PHASE_0" / "PHASE_1" / "PHASE_2" */
  phase: string;
  level: number;
  /** 生效所需潜能：判定条件是 `potentialRank <= 潜能 - 1`（潜能 1 = 无加成） */
  potentialRank: number;
  name: string;
  description: string;
  /**
   * 天赋候选的**子弹板**（`{key, value?, valueStr?}` 原样）。
   *
   * 为什么面板不用它、而「数值计算」页要用：天赋文案里的数值是占位符状态，附加伤害的数值只在
   * 黑板上（水月 `attack@mizuki_t_1.atk_scale` = 0.2/0.3/0.5）。键名没有字典，解释权在内核。
   */
  blackboard?: SkillBlackboardPair[];
  /** 天赋 prefab 的 key（区分「同一句文案的不同实现」，附加伤害解析时用作旁证） */
  prefabKey?: string;
}

/** 一条黑板参数（`skill_table` / `character_table` 里的 `blackboard[]` 原样，空值已丢弃）。 */
export interface SkillBlackboardPair {
  key: string;
  value?: number;
  valueStr?: string;
}

/**
 * 技能某一档对**攻击间隔**的改动（`base_attack_time` 的解码结果）。
 *
 * `mode`：`delta` = 间隔 += value（秒）；`mul` = 间隔 ×= value；`unknown` = 判不出——
 * 全库 8 个「不打普攻」的技能（停止攻击去治疗）。
 * 口径与证据见 `docs/research/集成战略_攻击间隔口径.md`；解码在抽取脚本里做，内核只负责算。
 */
export interface SkillIntervalChange {
  mode: "delta" | "mul" | "unknown";
  value: number;
}

/** `skill_blackboards.json` 的一项：与 `skills.json` 的 levels **同长同序**。 */
export interface SkillBlackboardLevel {
  blackboard: SkillBlackboardPair[];
  interval: SkillIntervalChange | null;
}

export interface SkillBlackboardEntry {
  levels: SkillBlackboardLevel[];
}

export interface SkillBlackboardsFile {
  count: number;
  skills: Record<string, SkillBlackboardEntry>;
}

/** 附加伤害机制表里的一段（`is_dps_mechanics.json`）：`kind = null` 表示文案没写种类、按主段算 */
export interface IsDpsMechanicExtra {
  kind: "physical" | "arts" | "true" | null;
  /** 相对攻击力的倍率（「额外造成相当于攻击力 50%」→ 0.5） */
  scale: number;
  /**
   * 这一条**自己的**触发条件（没有就是 null）。与行级 `condition` 并存：
   * 「A；对重量较轻的敌人则额外造成 B」里 A 无条件、B 有条件，只有分条记才不会被一起否掉。
   * 旧产物（2026-10-23 之前）没有这个字段，页面对缺失的情况退回行级条件。
   */
  condition?: string | null;
}

/**
 * 一条附加伤害机制（天赋候选一条 / 技能一档一条）。
 *
 * 天赋行带 `phase` / `potentialRank`（按练度挑档），技能行带 `level`（档位下标）；
 * 两者共用这个形状是刻意的——页面上「怎么挑到这一条」的逻辑与「这一条算什么」是两件事。
 */
export interface IsDpsMechanicRow {
  phase?: string;
  potentialRank?: number;
  prefabKey?: string;
  level?: number;
  /** 天赋在 `talents[]` 里的**原始下标**（模组按它覆盖同一条天赋） */
  talentIndex?: number;
  /** 非空 = 这是**模组改写后**的天赋（同一 talentIndex 的覆盖档） */
  moduleId?: string;
  /** 模组等级（1~3）；与 `moduleId` 一起用 */
  moduleLevel?: number;
  extra: IsDpsMechanicExtra[];
  /** 非空 = 有触发条件（对空中敌人 / 停顿目标 / …），默认**不计入** DPH */
  condition: string | null;
  /** 游戏原文（截断到 120 字，够页面展开看） */
  source: string;
  /**
   * `low` = 文案百分比与黑板值对不上，不计入。
   *
   * 两种合法形态在抽取侧都已认（2026-10-23）：黑板是加成后的值；或黑板是基座值、文案写着
   * 「30%（+5%）」（潜能 / 模组追加）。仍然 low 的是**真对不上**（元素伤害这类不支持的类型等）。
   */
  confidence: "high" | "low";
  /** 怎么解出来的（命中句 + 绑定的黑板键），审计用 */
  matchedBy: string;
}

export interface IsDpsMechanicsFile {
  count: number;
  talents: Record<string, IsDpsMechanicRow[]>;
  skills: Record<string, IsDpsMechanicRow[]>;
  /** 提到了额外/附加但**没算**的（下限 / 概率 / 持续伤害类），页面要能说清 */
  unsupported: { where: string; source: string; reason: string }[];
}

export interface Talent {
  /**
   * `character_table[].talents[]` 里的**原始下标**。
   *
   * 抽取时按「无候选」「唯一候选且 isHideTalent」丢弃过条目，所以导出数组的位置**不等于**原始下标
   * （全库唯一踩到的是埃癸斯：她的 `talents[0]` 是隐藏占位，真天赋原始下标为 1 却位于导出数组的 0）。
   * 模组的天赋覆盖用的是原始下标，必须拿这个字段去对，不能靠数组位置。
   */
  index: number;
  candidates: TalentCandidate[];
}

/**
 * 一条基建技能（RIIC）候选。同一槽位里的候选是**同一技能的升级档**，
 * 按 `(phase, level)` 解锁——升档时名字与数值都会变（能天使：精0「企鹅物流·α +20%」→ 精2「物流专家 +35%」）。
 */
export interface BaseSkillCandidate {
  /** 游戏数据里的 buffId（如 `trade_ord_spd[020]`），用于调试与去重 */
  id: string;
  phase: string;
  level: number;
  name: string;
  /** 描述已是最终文案（无占位符），自带 `<@cc.*>` / `<$cc.*>` 富文本标记 */
  description: string;
  /** 房间类型代码（CONTROL / POWER / MANUFACTURE / …），中文名查 `OperatorStatsFile.riicRooms` */
  roomType: string;
}

/** 一个基建技能槽位（含它的升级档）。 */
export interface BaseSkillSlot {
  candidates: BaseSkillCandidate[];
}

export interface OperatorStats {
  maxPotentialLevel: number;
  phases: OperatorPhase[];
  /** 信赖 100% 时的属性加成上限（favorKeyFrames 末帧） */
  favorMax: AttributeFrame;
  potentials: PotentialRank[];
  talents: Talent[];
  /**
   * 干员特性文本（游戏内原文，含 `<@ba.kw>…</>` 富文本标记）。
   * 取自 `character_table[].description`，已把残留占位符用 trait 候选的 blackboard 补齐，
   * 469/469 全覆盖。同一子职业内少数干员的文本会真的不同（如行箸的护佑者是 76%），故按干员存。
   */
  traitText: string;
  /**
   * 基建技能（RIIC）：0~2 个槽位（`buffChar` 恒有 2 个，但空槽会被丢掉，
   * 所以 104 名干员只有 1 个），槽内候选按 `(phase, level)` 升级。
   */
  baseSkills: BaseSkillSlot[];
  /**
   * 基建技能是从哪个基座干员继承来的；直接有数据时为 null。
   * 只有阿米娅的近卫 / 医疗两个形态会用到（`building_data.json` 里没有它们，
   * 依据是模组 `charId` 指向基座 `char_002_amiya`）。
   */
  baseSkillsInheritedFrom: string | null;
  moduleIds: string[];
  skillIds: string[];
  skillUnlocks: Record<string, { phase: string; level: number }>;
}

export interface OperatorStatsFile {
  count: number;
  frameFields: FrameField[];
  /** 房间类型代码 → 中文名（控制中枢 / 发电站 / …），取自 `building_data.rooms` */
  riicRooms: Record<string, string>;
  operators: Record<string, OperatorStats>;
}

export interface SkillLevel {
  name: string;
  /** 已把 {占位符}（含 {-max_hp:0%} 这类带符号键）替换为具体数值 */
  description: string;
  /** 覆盖攻击范围的 rangeId；为空表示该技能不改变范围 */
  rangeId: string | null;
  skillType: string;
  durationType: string;
  duration: number | null;
  spType: string | number;
  spCost: number | null;
  initSp: number | null;
  increment: number | null;
  maxChargeTime: number | null;
  /**
   * 技能能力的 prefab id（与技能 id 常同形，但不是同一个字段）。
   * 「数值计算」页用它区分同一技能的多套形态；通用技能共用 `skcom_*` 的 prefab。
   */
  prefabId?: string;
}

export interface SkillDetail {
  id: string;
  /**
   * 客户端图标文件名（不含扩展名）。规则为 `skill_icon_<iconId>`，
   * iconId 为空时回退为 skillId；通用技能共用图标（如 `skcom_powerstrike[2]`）。
   */
  iconId: string;
  name: string;
  /** 10 档：索引 0~6 = 等级 1~7，索引 7~9 = 专精 1~3 */
  levels: SkillLevel[];
}

export interface SkillsFile {
  count: number;
  skills: Record<string, SkillDetail>;
}

export interface ModulePhase {
  equipLevel: number;
  bonus: Partial<Record<FrameField, number>>;
  /**
   * 该等级对**干员特性**的覆盖。候选列表（全量实测每个等级恰好 1 条；存成列表是为了
   * 复用与基座天赋同一套「按潜取最高档」逻辑）。
   */
  trait: ModuleTraitEffect[];
  /**
   * 该等级对**天赋**的覆盖。`index >= 0` = 替换基座第 N 个天赋，`index < 0` = 追加一条全新天赋。
   * 同一 index 可能有多个潜能档（如麦哲伦模组 Lv2 的潜1 版「23秒」与潜5 版「25（+2）秒」）。
   */
  talents: ModuleTalentEffect[];
  /**
   * 该等级把**干员本人的普通攻击范围**换成哪个 `rangeId`（空数组 = 不改）。
   * 11 个模组会换（如夜莺 / 白面鸮的 `y-2` → `y-3`）。
   */
  range: ModuleRangeEffect[];
}

/**
 * 模组给**干员本人**换的攻击范围。
 *
 * 只收游戏数据里 `displayRangeId: true` 的候选 —— 这个字段的意思就是「该 rangeId 要显示在
 * 干员的攻击范围面板上」。同名字段出现在 `displayRangeId: false` 的候选上时是天赋 / 召唤物
 * 自己的范围（散射手的「前方一横排」子范围 `1-3`、傀儡师的替身范围 `x-4`），不在此列。
 * 见 `docs/guides/数据管线与资源生成.md` §2.1 第 9 条。
 */
export interface ModuleRangeEffect {
  phase: string;
  level: number;
  potentialRank: number;
  rangeId: string;
}

/**
 * 模组对特性的覆盖。
 * `override` 与 `append` **可以同时非空**（全库 12 例，塔露拉/玛恩纳这类「替代形态」干员）：
 * 语义是「先把特性正文整体换掉，再追加一句」，不是二选一。
 */
export interface ModuleTraitEffect {
  phase: string;
  level: number;
  potentialRank: number;
  /** 整体替换特性正文；null = 不改正文 */
  override: string | null;
  /** 追加到特性正文之后的一句；null = 不追加 */
  append: string | null;
}

/** 模组对天赋的覆盖。`index < 0`（数据里是 -1）表示追加一条全新天赋，如杜宾模组的「实训义务」。 */
export interface ModuleTalentEffect {
  index: number;
  phase: string;
  level: number;
  potentialRank: number;
  name: string;
  description: string;
}

export interface ModuleDetail {
  id: string;
  charId: string;
  name: string;
  /** 截断至 200 字的简介（完整文案见 PRTS） */
  desc: string;
  /** INITIAL = 证章（解锁模组系统，无属性加成、phases 为空）/ ADVANCED = 特化模组 */
  type: string;
  category: string;
  subProfAbbr: string;
  color: string;
  unlockPhase: string;
  unlockLevel: number;
  unlockFavors: Record<string, number>;
  phases: ModulePhase[];
}

export interface ModulesFile {
  count: number;
  modules: Record<string, ModuleDetail>;
}

export interface RangeDetail {
  id: string;
  direction: number;
  /** [row, col] 网格；相对干员所在格的偏移 */
  grids: [number, number][];
}

export interface RangesFile {
  count: number;
  ranges: Record<string, RangeDetail>;
}

// ---------------------------------------------------------------------------
// 「集成战略 → 关卡信息」页（沉沦者的黑流树海 / rogue_6）
// `public/data/is_stages.json`，由 `scripts/extract_is_stages.py` 生成，口径见 `docs/adr/0024`。
// ---------------------------------------------------------------------------

/**
 * 一条关卡条目（`details.rogue_6.stages` 的一条）。
 * 普通关与紧急关**共用同一张地图**，所以它们不是两条独立记录，而是同一个 level 下的两个 variant。
 */
export interface IsStageVariant {
  id: string;
  /** ISW-NO 作战 / ISW-DF 险路恶敌 / ISW-DU 狭路相逢 / ISW-SP 特殊 */
  code: string;
  name: string;
  /** 已解析的富文本（含 `<@rolv.*>` 标记），交给 `RichText.vue` 渲染 */
  description: string;
  /** 紧急关特有的那句说明（普通关为 null） */
  eliteDesc: string | null;
  /** NORMAL / FOUR_STAR */
  difficulty: string;
  isElite: number;
  isBoss: number;
  /** 紧急关指向它的普通关 id（普通关为空串）；数据里 34 条紧急关全部有值 */
  linkedStageId: string;
  /** 特殊节点 id（`boss_shdbjg` 这类），只有 10 个首领关有 */
  specialNodeId: string | null;
  loadingPicId: string | null;
}

/** 关卡设定（`options` 的白名单子集）。 */
export interface IsStageOptions {
  characterLimit: number | null;
  maxLifePoint: number | null;
  initialCost: number | null;
  maxCost: number | null;
  costIncreaseTime: number | null;
  moveMultiplier: number | null;
}

/** 关卡敌人池的一条（`enemyDbRefs`）。`overrides` 是该关对这只敌人的数值覆盖。 */
export interface IsStageEnemyRef {
  id: string;
  /** enemy_database 的级别档位（0/1/2） */
  level: number;
  /** true = 数值取自 enemy_database；false = 内联变体，属性全在 `overrides` 里 */
  useDb: boolean;
  /** 三级来源解析出的名字（overwrittenData → 图鉴 → enemy_database → id） */
  name: string;
  overrides: Record<string, number> | null;
  /**
   * **伪装目标**：这只敌人在本关伪装成谁（敌人 id），没指定就是 null。
   *
   * `enemy_2133_shdopl`「空值体」的基础描述就是「初始伪装成一个单位，受到伤害后现身」，
   * 目标写在 `overwrittenData.talentBlackboard` 的 `summon.enemy_key`（抽取口径 14）。
   * ro6 里只有 `enemy_2133_shdopl*` 用这个 key，共 34 种目标；`1-1` 是「乌萨斯平民」、
   * `6-2` 是「猎犬proto」、`t-2` 是「圆仔」。⚠️ 别和 `spawn_1.enemy_key` 那种「召唤别的敌人」混。
   */
  disguiseAs: string | null;
  /**
   * **「伪装成红门」**：这只敌人出场后要先站多久才现形（`“中点”` / `“终点”` /
   * `自助出餐终端原型机` 那一族）。见 `isStageModel.ts::gateStayOf` 与
   * `extract_is_stages.py::gate_stay_of`：`sec` = 最后一次召唤 + 5 秒，
   * `summons` 是天赋里 `spawn_N.*` 那几套召唤程序的原始参数（界面提示用）。
   */
  gateStay?: IsStageGateStay;
}

/** 天赋 `spawn_N.*`：一套召唤程序（每隔 `interval` 秒按 `branch` 召唤一只 `enemy`，共 `count` 次）。 */
export interface IsStageGateSummon {
  /** 天赋里的组名：`spawn_1` / `spawn_2`（ro6 的 5-1 有两套并行程序） */
  program: string;
  /** 首次召唤时刻（秒，相对这只敌人出场） */
  start: number;
  /** 召唤间隔（秒） */
  interval: number;
  /** 召唤次数（含首次） */
  count: number;
  /** 最后一次召唤的时刻 = `start + (count-1) × interval` */
  last: number;
  /** 触发的分支名（`branches` 的键） */
  branch: string | null;
  /** 召唤出来的敌人 id */
  enemy: string | null;
}

/** 「伪装成红门」的站桩信息：`sec` 秒后现形，然后才开始走路线。 */
export interface IsStageGateStay {
  /** 现形时刻（秒，相对出场）= 所有程序最后一次召唤 + 5 */
  sec: number;
  summons: IsStageGateSummon[];
}

/** 一条出怪/演示动作（`waves[].fragments[].actions[]` 与 `branches[].phases[].actions[]` 共用）。 */
export interface IsStageAction {
  /** SPAWN 刷怪 / ACTIVATE_PREDEFINED 激活预置装置 / EMPTY 空 / DISPLAY_ENEMY_INFO 等 */
  actionType: string;
  /** 敌人 id、预置装置别名（`trap_321_shnbox#1`）或 null */
  key: string | null;
  count: number | null;
  preDelay: number | null;
  interval: number | null;
  routeIndex: number | null;
  /** 难度分组门槛：只有被该难度的 `level_hidden_group_enable` 打开时才会出现 */
  hiddenGroup: string | null;
  /** 非空 = 这一条属于一个「加权随机组」（同名组内互斥） */
  randomSpawnGroupKey: string | null;
  /**
   * 随机组内的「包」标记。语义是**「被抽中者带出来的白名单标记」**（不是「先抽包」）：
   * 它放行同段里带同一标记的「后续」动作，所以一个组往往决定「这一路后面刷哪一整串」。
   * ⚠️ 随机组那一档自 2026-10-XX 起**不上屏**，这个字段目前由内核与自检脚本用（口径留档在
   * 研究文档 §9 与指南 §2.7 条 22）。
   */
  randomSpawnGroupPackKey: string | null;
  weight: number | null;
  /** true = 不阻挡波次推进 */
  dontBlockWave?: boolean;
  /** true = 无害且始终计为已击杀 */
  isUnharmfulAndAlwaysCountAsKilled?: boolean;
  /** true = `routeIndex` 指向 `extraRoutes` 而不是 `routes`（ro6 全量未出现） */
  useExtraRoute?: boolean;
}

export interface IsStageFragment {
  preDelay: number;
  actions: IsStageAction[];
}

export interface IsStageWave {
  preDelay: number;
  postDelay: number;
  /** 下一波的最长等待；-1 = 等上一波清完（ro6 全是 -1） */
  maxTimeWaitingForNextWave: number | null;
  fragments: IsStageFragment[];
}

/**
 * 路线上的一步**行为**（不是坐标）。`WAIT_FOR_SECONDS` / `DISAPPEAR` 在关卡数据里是
 * 「停一下 / 消失」，不算路径点，所以单独列在这里；`appear` 是传送落地（它**算**路径点，
 * 这里只是把「什么时候落地」也记一份，播放器要靠它决定从哪一刻开始从新点出发）。
 * 元组比对象省约一半体积（875 条路线 × 平均 1.1 个事件），所以用元组：
 *   `["wait", 秒, [r,c] | null]` / `["disappear", [r,c] | null]` / `["appear", [r,c]]`
 */
export type IsStageRouteEvent =
  | ["wait", number | null, [number, number] | null]
  | ["disappear", [number, number] | null]
  | ["appear", [number, number]];

/**
 * 一条出怪路线（产物顶层 `routes` 去重池里的一项）。**池是全库共用的**：
 * 2633 条路线里只有 875 种不同形态，逐关内联要 +927 KB，去重后只 +98 KB，
 * 所以每关的 `routes` 是 `routeIndex → 池键` 的稀疏索引。
 *
 * ⚠️ 这与地图页（卫戍协议）的路线口径同源但**不是同一个类型**：那边是
 * `NormalizedRoute`（带 `steps`、按地形寻路），这里只带关卡数据原文给出的
 * **路径点**（落脚点）与**行为事件**——播放器按路径点连线、按事件做停顿/传送。
 */
export interface IsStageRoute {
  /** WALK 地面 / FLY 飞行（`E_NUM` 空占位整条不入池，见抽取脚本口径 20） */
  motionMode: string;
  /** 起点 → 各落脚点 → 终点（`[row, col]`），连续同格已合并 */
  waypoints: [number, number][];
  /** 沿线的行为事件（等待 / 消失 / 传送落地），按先后 */
  events: IsStageRouteEvent[];
  /**
   * **等待发生在路径的哪一步**：`[[在路径点第几个之后, 秒], …]`（`afterWaypoint` = 该等待发生时
   * 已落定的路径点个数，0 = 出场前就在原地等；第 1 个路径点是起点，所以「出场后、还没走」= 1）。
   *
   * 为什么必须有它：`events` 与 `waypoints` 是两个**互不关联**的数组、等待的位置又全是占位
   * （实测 1077 个等待里 871 个没坐标、0 个能对回路径点），所以只有它才能还原交错顺序。
   * 反例：`1-4` route 11（起点 (2,4) → 终到 (3,7)、中间一个 180 秒等待、**一个 MOVE 都没有**）
   * ——没有它会被画成「先走完再干等」，与实机的「原地驻守 180 秒再走」相反。
   *
   * 非递减；条数与 `events` 里 `wait` 的条数一致；秒数之和等于它们的合计。
   * 旧产物没有这一列时，播放器按「等待都在最后一次移动之后」兜底（见 `timelineModel.ts`）。
   */
  waits?: [number, number][];
  /**
   * **「等到本片段第 N 秒」型等待**：`[[在路径点第几个之后, 片段第几秒], …]`。
   *
   * 来自 `WAIT_CURRENT_FRAGMENT_TIME` 检查点（全库 127 处 / 22 关，去重进池后 61 条路线、每条
   * 1 处，2026-10-28 补）。**它不是「等 N 秒」**：`time` 是片段内的时间点，换算成等待要减去
   * 「已经走过的秒数」，所以不能并进 `waits`（并进去会让 4-3 / 1-4 那种 `time` 早于出场时刻的
   * 动作凭空等一大段）。
   *
   * 典型例子：`2-5`「枝头陷阱」的「“襁褓”」与「聆风猎手」t=0 就在场上，`waitsAt` 让它们
   * 原地潜伏到片段第 130/140 秒才出发（用户 2026-10-28 报的正是「开局就在的敌人直接开始移动」）。
   */
  waitsAt?: [number, number][];
}

export interface IsStageBlackboardEntry {
  key: string | null;
  value: number | null;
  valueStr: string | null;
}

export interface IsStageRune {
  key: string;
  /** NORMAL / FOUR_STAR / SIX_STAR / ALL / OPTIONAL */
  difficultyMask: string;
  professionMask?: number | string | null;
  buildableMask?: string | null;
  blackboard: IsStageBlackboardEntry[];
}

export interface IsStageGlobalBuff {
  prefabKey: string | null;
  blackboard: IsStageBlackboardEntry[];
}

/**
 * 一条主天气（`modules.rogue_6.weather.mainWeatherData` 的一条）。
 * 10 种天气 × 早/中/晚 3 档 = 30 条；`type` 是天气种类，`level` 是档位。
 * 页面只用它说明「外因门槛」是哪个机制、游戏原文怎么写的。
 */
export interface IsStageWeather {
  /** `rogue_6_weather_1_a` 这类唯一 id */
  id: string;
  /** 天气种类：同一种天气的三档共用（`rogue_6_weather_1`） */
  type: string;
  /** 天气名（「“黑流地脉”」） */
  name: string;
  /** 档位 1/2/3 */
  level: number;
  /** 早期 / 中期 / 晚期 */
  levelName: string;
  isPositive: boolean;
  /** 游戏原文的效果说明（「关卡中出现额外的猎犬proto，敌方攻击+10%，生命+10%」） */
  functionDesc: string;
}

/**
 * 一条外因门槛：某个 hiddenGroup 由**关卡之外**的机制打开。
 *
 * ro6 只有四个：`shsdgo` / `shsdgo2` / `shsdgo3` / `shsdgo4` → `rogue_6_weather_1`（黑流地脉）。
 * 抽取脚本按「该组的出场敌人集合 ⊆ 某条天气描述里点名的敌人名」推导，见
 * `scripts/extract_is_stages.py::derive_external_gates` 与 `docs/adr/0024` 决策 4。
 *
 * ⚠️ 只到「组 → 天气种类」这一层：**哪一档天气开哪一组在客户端数据里查不到**
 * （启用清单走 `level_hidden_group_enable_layer`，全库 0 命中），所以这里没有档位字段。
 */
export interface IsStageExternalGate {
  group: string;
  weatherType: string;
}

/**
 * 一条**状态门槛**：某个 hiddenGroup 由「玩法状态」打开（既不是本次难度、也不是天气）。
 *
 * ro6 只有两个（2026-10-14，78.2.0【内容拓展·一】引入）：`shadvr` / `shadvr2`，
 * 里面只有「探险者」`trap_344/345` 与「沉沦的探险者」`trap_348/349` 这四个**装置**。
 * 它们出不出取决于探险者的存活状态（`events` 里的 `shadvrAliveEventId=exit` /
 * `shadvrDieEventId=killed`），与难度无关 —— 所以**不能**混进「本难度不出场」。
 *
 * 抽取脚本按 `modules.<topic>.gridZone.moduleConsts` 里 `*TrapIds` 点名的装置推导，
 * 见 `scripts/extract_is_stages.py::derive_status_gates`。
 */
export interface IsStageStatusGate {
  /** `hiddenGroup` 原文（`shadvr` / `shadvr2`） */
  group: string;
  /** 展示用短名：「探险者状态」（取组内动作最多的装置名 + 「状态」） */
  label: string;
  /** 这一组里出现的装置 id（全组，不只是被 `moduleConsts` 点名的那些） */
  traps: string[];
  /** 会在哪些关卡里出现（`levelId`），页面用来把没见过这个词的读者挡一下 */
  levels: string[];
  /** `moduleConsts` 里的 `*EventId`（`shadvrAliveEventId` → `exit` …），原样搬 */
  events: Record<string, string>;
  /** `moduleConsts` 里的 `*FinalRelicId`（`rogue_6_relic_final_8`「祭日之契」），没有就是 null */
  finalRelicId: string | null;
}

/**
 * 一条**「同一关的另一个版本」**：藏品 buff `change_stage` 的 `from` / `to`（抽取口径 26）。
 *
 * ro6 共 7 条 / 2 个藏品：
 *   - 「谒日之祈」`rogue_6_relic_final_7` **6 条**：`ro6_b_1…ro6_b_3_b` → 各自的 `_dlc1`。
 *     这就是页面「熄日余径」开关背后的东西（区域关那 25 组**不在**这里，它们的探险者是
 *     `level_hidden_group_enable` 难度 rune 打开的状态门槛）。
 *   - 「生命蓝图」`rogue_6_relic_final_10` **1 条**：`ro6_b_7`「熄日」→ `ro6_b_7_b`，
 *     对应 usage 原文「盲目者所见中的险路恶敌出现额外敌人」（多 6 只「猎犬proto」）。
 *
 * ⚠️ `_dlc1` 只是 stage id 上的命名习惯，**不是判据**：`b-7` 的那一版尾段是 `-b`。
 * 页面合并只认这张表（外加 `_dlcN` 尾段当兜底，见 `src/isStageModel.ts::mergeVersionRows`）。
 */
export interface IsStageLevelChange {
  /** 基础关 level id（`level_rogue6_b-7`） */
  from: string;
  /** 另一个版本的 level id（`level_rogue6_b-7-b`） */
  to: string;
  /** 打开这一版的藏品 id（`rogue_6_relic_final_10`） */
  relicId: string;
  /** 藏品名（「生命蓝图」）——除「谒日之祈」外，页面直接拿它当开关文案 */
  relicName: string;
  /** 藏品 usage 原文（页面当开关的悬停说明） */
  usage: string;
}

/**
 * `details.<topic>.gameConst` 里**池门控要用的那几个 id**。
 *
 * 反编译定案（`docs/research/集成战略_隐藏组与随机出怪_反编译定案.md` §3.4）：
 *   - `mimicEnemyIds` → `RoguelikeBattleUtil.CheckIsMimicEnemy(key)`（RVA 0xCD1460）就是
 *     「key 在这个数组里」。含这类成员的随机组进 **隐藏敌人池**（`m_mimicEnemyGroups`）。
 *   - `goldChestTrapId` → `CheckIsGoldTrap(key)`（RVA 0xCD1360）**只把这一个 id 拿出来比**
 *     （`gameConst + 0x80`），**不是**那四个箱子 id。含它的组进 **金箱池**（`m_mimicTrapGroups`）。
 *     ro6 一个关卡都没用到这个装置 → ro6 的金箱池是空的、`goldTrapCnt` 不起作用。
 *   - `boxTrapIds` 四个箱子 id **不参与**上面两个判定，只给页面标箱子档位用。
 */
export interface IsStageGameConst {
  mimicEnemyIds: string[];
  goldChestTrapId: string | null;
  boxTrapIds: Record<string, string | null>;
}

/**
 * 条件分支的**触发者**（`branch_id` 的来源，抽取口径 16~18）。
 *
 * 分支不在战前排期里，要等黑板上出现 `*branch_id` 才触发。三层来源：
 * 装置实例的 `overrideSkillBlackboard`、敌人覆写的天赋/技能黑板（键带前缀，
 * `Killed.branch_id` = 击倒时…），以及**关卡没写时**基础表里的默认值。
 */
export interface IsStageBranchTrigger {
  kind: "trap" | "enemy";
  /** 装置别名（`trap_323_shsbox#1`）或敌人 id */
  id: string;
  /**
   * 黑板键的**原始**键名（`branch_id` / `Killed.branch_id` / `spawn_1.branch_id` /
   * `branch_id_advance` / `talent@branch_id` / `RunToNearestHole.branch_id`）——
   * 触发时机的依据，页面上由内核 `triggerMomentLabel` 译成中文。
   * 口径 18 的条目恒为 `"embedded"`（分支名写在装置资源里，没有黑板键）。
   */
  key: string;
  /**
   * 触发者的**来源**。⚠️ **只在数据里保留、页面上不显示**：将来核对口径时要能分清
   * 哪条是关卡里写死的、哪条是基础表默认值、哪条是相关性定案。
   *   - `level`：写在这一关的关卡文件里（147 条）
   *   - `base`：基础表的默认值（口径 17；关卡覆盖与技能/天赋黑板**按键合并**，关卡优先）
   *   - `device`：只写在装置资源（prefab）里、任何 JSON 都查不到（口径 18）
   */
  src: "level" | "base" | "device";
}

/**
 * 分支的「**时机**」（抽取口径 19）：`PickRandomBranchPhase` 动作节点挂在 buff 模板的哪个事件上。
 *
 * 全库 8447 个 buff 模板里只有 11 个带这个节点，键是**分支基名**（不带 `_<数字>` 后缀）：
 * `shsbox` ← `trap_shsbox_s`（`ON_TAKE_DAMAGE`，即**坏箱受到伤害时**取相位）。
 * 它比黑板键名更准——宝箱关那 62 条 `shsbox_N` 的时机不是「装置被激活时」而是「受到伤害时」。
 */
export interface IsStageBranchMechanic {
  /** buff 模板 key（`trap_shsbox_s`） */
  template: string;
  /** 事件名（`ON_BUFF_START` / `ON_BUFF_TRIGGER` / `ON_TAKE_DAMAGE`） */
  event: string;
  /** 事件的中文时机（「受到伤害时」） */
  label: string;
}

/**
 * **区域（zone）** —— 游戏里把这一期分成 6 个区域（玩家口语叫「层」），每个区域有自己的名字
 * 与通关目标。名字/描述/目标都取自 `details.rogue_6.zones` 与
 * `modules.rogue_6.gridZone.zoneMissionBannerData[zoneId].bannerText`。
 */
export interface IsStageZone {
  id: string;
  /** 区域序号（1~6），列表分组标题用 */
  index: number;
  name: string;
  description: string;
  /** 这一区域的通关目标原文（带富文本标记，交给 `RichText` 渲染） */
  goal: string;
  backgroundId: string;
  iconId: string;
}

/** 一个「关卡」= 一张地图 + 1~3 条 stage 变体。 */
export interface IsStageLevel {
  levelId: string;
  /**
   * `groupKind` = `zone` 时是**区域序号**（"1"…"6"），其余是分组 key（= `groupKind`）。
   * ⚠️ 2026-10-XX 起 `zone` 取代了旧的 `floor` 叫法（游戏术语是「区域 / zone」）。
   */
  groupId: string;
  /**
   * 分类（口径 20）：`zone`（6 个区域里的普通作战 `N-x`）/ `boss` 险路恶敌 /
   * `event` 事件作战 / `resident`「"居民"据点」/ `hunt` 追猎 / `duel` 狭路相逢 / `other`。
   *
   * ⚠️ 游戏数据里**没有** stage→类别的字段，这一层是「命名约定 + 一条数据支撑
   * （居民据点取自 `rogue_6_relic_cargo_11` 的黑板）+ 用户口径」，见 `docs/adr/0024` 决策 15。
   */
  groupKind: string;
  /** 分组标题（区域组是「区域 1 · 玻利瓦尔肤层」，其余是类别名） */
  groupLabel: string;
  /**
   * 这张图**可能出现的区域**（`zones[].id`）。空数组 = 跨区域（险路恶敌 / 事件作战 / 追猎 /
   * 狭路相逢都不限区域）；「"居民"据点」是 2~3 个（强买强卖 / 枯枝 → 区域 1~3，
   * 进退趋同 / 败叶 → 区域 4~5）。
   */
  zones: string[];
  /**
   * 瓦片网格尺寸 `[行, 列]`（关卡 `mapData.map` 的形状）。
   *
   * 波次展示要把路线叠在预览贴图上，需要一个 `[0,rows]×[0,cols]` 的连续坐标域来解单应。
   * 「每格是什么地形」除下面那一列通行性外仍然不收（那是地图页的棋盘口径，见 `docs/adr/0024` 决策 3）。
   */
  mapSize: [number, number];
  /**
   * **地面通行网格**：一行一个字符串、一字符一格（与 `mapData.map` 同坐标系）。
   *   · `.` = 普通可走格（游戏数据 `passableMask` 是 `ALL` / `WALK_ONLY`）
   *   · `B` = 蓝门 `tile_end`（我方目标点）┐
   *   · `R` = 红门 `tile_start`（出怪点）  ├ 这三种在 ro6 都是 `ALL`，**可走**
   *   · `H` = 地洞 `tile_hole`            ┘
   *   · `#` = 地面敌人不可走（`FLY_ONLY` 等）
   *
   * ⚠️ **可走 == 字符不是 `#`**（字母只在可走时才打；别的期万一有不可走的门也落成 `#`）。
   *
   * 为什么这一列必须进产物：路线要**按游戏的做法逐段寻路**（见 `docs/adr/0024`
   * 「2026-10-06 第六次更正：路线逐段寻路」一节），
   * 而「两点之间画直线」会让 31% 的路线穿墙（2026-10-06 全量核对，见 `scripts/gridPath.ts`）。
   * 判据用 `passableMask` 而不是 tileKey 白名单 —— 门、地洞、火山这些在游戏数据里都是 `ALL`。
   * 那几个字母还给连续时间轴判 `clip` 的**终点种类**用（蓝门 / 地洞 / 禁区高台）——
   * 关卡数据里的 `tileKey` 不进产物，没有它们就只能靠锚点坐标反推（多格门会认错）。
   */
  mapGrid: string[];
  /**
   * **语义锚点**：游戏画在格子上的特殊格，按种类分组。
   * 波次播放的标定拿它们当锚点（比棋盘四角好认得多，见 `IsMapAnchor`）。
   * ⚠️ 权威来源是 `mapData.tiles` 的 `tileKey`，**不是** `routes[].startPosition`——
   * 后者与门格子并不重合（`4-5`：路线起点 `(2,0)`…，真正的红门 `(0,2)`…）。
   *
   * 选取口径（`scripts/extract_is_stages.py::tile_anchors`）：特殊格**逐格**进候选 →
   * 同类 ≤3 / 总数 ≤7 → 不足 5 个补可通行格 → **覆盖不足（行/列任一 <50%）继续补**
   * （`t-2` 的 6 个特殊格全在左两列，补一颗花纹地砖 `floor (2,9)` 才压得住右边）。
   * 所以 `floor` 有两种来路：数量不够（`c-9`）和几何退化（`t-2` / `2-2`）。
   */
  tileAnchors: Record<string, [number, number][]>;
  variants: IsStageVariant[];
  options: IsStageOptions;
  enemyRefs: IsStageEnemyRef[];
  runes: IsStageRune[];
  /**
   * `routeIndex → 产物顶层 `routes` 去重池的键`（**稀疏字典，不是数组**）。
   * 只含**本关被 SPAWN 引用到**的路线；`E_NUM` 空占位整条不入池。
   * 用字典而不是数组：一条路线在 `routes[]` 里可能是第 60 项，数组要塞 60 个 null。
   */
  routes: Record<string, string>;
  /**
   * **由 `hydrateRoutes()` 在数据加载后挂上**的路线本体（`routes` 的键 → 路线）。
   * 它不是产物里的字段（产物只在顶层存一份池），挂上是为了让内核按 `routeIndex` 取路线时
   * 不必把池一层层传进 `waveTimeline` / `spawnRoster`。
   */
  routePool?: Record<string, IsStageRoute>;
  /**
   * **由 `hydrateRoutes()` 在数据加载后挂上**的敌人基础移速表（产物顶层 `enemySpeeds` 的引用）。
   * 与 `routePool` 同一个理由：内核算时长时要按敌人 id 查移速，一层层传参太啰嗦。
   */
  enemySpeeds?: Record<string, number>;
  /**
   * **由 `hydrateRoutes()` 在数据加载后挂上**的「待命」秒数表（产物顶层 `enemyStandbys` 的引用）。
   *
   * 待命（`enemy_slumber`）**不在路线里**：2-3 那四只原地出场的空值体(魔剑士)的路线一个
   * `WAIT_FOR_SECONDS` 都没有，秒数在敌人天赋黑板 `revive.unmove_duration`（ro6 全是 150）。
   * 内核 `standbySecondsOf()` 先看这一关的 `disguiseAs`（空值体伪装成谁就待命多久）再看自己。
   */
  enemyStandbys?: Record<string, number>;
  waves: IsStageWave[];
  /**
   * 条件分支（首领召唤 / 逃跑分支 / 坏箱放怪…）：分支名 → phases。
   *
   * ⚠️ 与 `waves` 是**两套排期**：分支里的动作在战前不会出场，要等 `branch_id` 触发。
   * 所以这一档既不能混进波次时间轴，也不能算进「出场敌人」。
   */
  branches: Record<string, { preDelay: number; actions: IsStageAction[] }[]>;
  /**
   * 分支名 → 触发者。**只含能找到触发者的分支**（口径 16~18：关卡黑板 / 基础表默认值 /
   * 装置资源）。ro6 现在只剩 `b-3` 的 `shsbox` 一条**故意留空**——它的触发装置由 BOSS
   * 埃尔伯特退场后在战斗中生成，不在关卡预置里（研究文档 §3.7），页面对这种分支另有说明。
   */
  branchTriggers: Record<string, IsStageBranchTrigger[]>;
  globalBuffs: IsStageGlobalBuff[];
  /**
   * **被 `hiddenGroup` 门控的预置装置实例的落点**：动作 key（`trap_344_shadvr`，或带别名的
   * `trap_219_fttreant#5`）→ 装置与它在棋盘上的那一格。
   *
   * 为什么需要它：这类装置由 `ACTIVATE_PREDEFINED` 放下，而**动作里没有位置**——`routeIndex`
   * 指向的是 `routes` 里那条全零占位路由（客户端拿它当句柄用），照着读只会得到 (0,0)。
   * 真正的落点在关卡文件的 `predefines.tokenInsts[].position`（见 `scripts/extract_is_stages.py`
   * 的 `conditional_traps`）。坐标已换算到 `mapData.map` 的坐标系（与 `mapGrid` / 路线同一套）。
   *
   * 页面用它给「探险者」这类友方装置画标记（2026-10-21）；ro6 里 25 关各带 `shadvr` / `shadvr2`
   * 两条（第 3 层两版同格、第 4/5 层分开），`s-1` 是「沉沦的探险者」那两条。
   */
  conditionalTraps: Record<string, IsStagePredefSlot>;
}

/** 一个被 `hiddenGroup` 门控的预置装置实例（`conditionalTraps` 的值）。 */
export interface IsStagePredefSlot {
  /** 装置本体名（`trap_344_shadvr`；别名里的 `#N` 不在它身上） */
  characterKey: string;
  /** 棋盘坐标 `[行, 列]`（0 起，与 `mapGrid` / `tileAnchors` 同一套坐标系） */
  tile: [number, number];
}

/**
 * 地图贴图上的一个**锚点**（标定用）。`pos` 是**源图像素**（0~512 空间）。
 *
 * ⚠️ 锚点**只用「游戏画在格子上的特殊格」**，**不用棋盘四角**（用户 2026-10-05：
 * 「不要用角点矫正，集成战略地图的角点人很难正确定位。尽量用红蓝门或其他特殊格子。」）。
 * 按「人眼好不好认」排序：
 *   · `red` 红门（`tile_start`）/ `blue` 蓝门（`tile_end`）——最清楚，路线本来就挂在这上面；
 *   · `hole` 地洞 / `infection` 感染地面 / `volcano` 火山 / `pollution` 污染地面 / `fence` 围栏 /
 *     `ftstart` 飞行起点——都是**美术上明显异常**的地形；
 *   · `tel` 传送点（`tile_telin` + `tile_telout` 成对贴在一起，按**聚簇**算一个锚点）。
 * 68 关里每一关都有 ≥3 个这类锚点，所以四角是**完全不需要**的。
 */
export interface IsMapAnchor {
  /** 稳定 id：`red:3:0` / `tel:1.5:2.5`（kind + 瓦片坐标，跨会话可对） */
  id: string;
  /** 锚点种类（决定把手颜色与展示名） */
  kind: "red" | "blue" | "hole" | "infection" | "volcano" | "pollution" | "fence" | "ftstart" | "flystart" | "tel" | "floor";
  /** 展示名（「红门1」「地洞2」「传送点1」…） */
  label: string;
  /** 这个锚点在哪个格子（成对传送点是两格的中心，可能是 `.5`） */
  tile: [number, number];
  /** 出厂位置（源图像素） */
  pos: [number, number];
}

/**
 * 地图预览贴图的**标定**（`public/data/is_map_calibration.json`，由
 * `scripts/gen_is_map_calibration.py` 生成）。
 *
 * 波次播放要把瓦片坐标画到贴图上，而贴图是**透视成像**，所以两者之间是一个映射：
 * 锚点 ≥ 4 个解单应（能表达透视）、3 个退化成仿射（仍保留横向透视缩放）。
 *
 * ⚠️ 默认值**按棋盘尺寸共用**（`sizes`，ro6 只有 13 种尺寸 → 标 13 次覆盖 71 张图）；
 * 页面上还能对**单张图**覆盖（`config.isMapCalibrationByImage`，优先级更高）。
 * 运行期取值优先级：**config 单图 > config 同尺寸 > 本文件**，见内核 `mapCalibrationFor`。
 *
 * ⚠️ 位置一律存**归一化坐标**（0~1，乘以 `srcSize` 得源图像素）：贴图入库时被
 * **非等比拉伸**成 16:9，用归一化坐标 + 同一个 16:9 容器就能让那次拉伸自动抵消
 * （均匀缩放作用在单应上还是单应）。
 */
export interface IsMapCalibrationFile {
  kind: string;
  topicId: string;
  /**
   * ⚠️ **历史字段**：512 方形贴图空间的参考边长，只对 `source: "legacy"` 那批
   * 由匀距模型算出来的坐标有意义（`pos × srcSize` 得当时那张 512 图的像素）。
   * 运行期**只读归一化的 `pos`**，这个字段不参与任何计算。
   */
  srcSize: number;
  /** 预览图画布宽（`public/is-map-preview/*.avif`，当前 1280）——`pos` 的归一化分母之一 */
  srcWidth?: number;
  /** 预览图画布高（当前 720）；`pos.y × srcHeight` 才是预览图上的像素 */
  srcHeight?: number;
  /** 人读的说明（口径留档） */
  note: string;
  imageCount: number;
  /** 有多少种棋盘尺寸（默认值按它共用） */
  sizeCount: number;
  /** 实测（`measured`，在实机截图上量门框拟合）/ 模型（`legacy`，匀距网格初值）各多少张 */
  measuredCount?: number;
  legacyCount?: number;
  sizes: Record<
    string,
    {
      mapSize: [number, number];
      /** 「棋盘四角」的出厂位置（归一化 `[左上, 右上, 左下, 右下]`），按尺寸共用 */
      defaultCorners: [number, number][];
      imageCount: number;
    }
  >;
  images: {
    file: string;
    levelId: string;
    mapSize: [number, number];
    /** `sizes` 的键（如 `"8x12"`） */
    sizeKey: string;
    /**
     * 这张图的锚点是怎么来的（按可信度排）：
     * - `manual`：**人在标定面板上拖出来的**（从 `config.isMapCalibrationByImage` 合并进产物，
     *   由 `gen_is_map_calibration.py --merge-config` 固化；重跑生成器时原样保留，见 `carry_manual`）。
     *   配置里没拖过的锚点用那几颗人工点拟合的单应**投影**出来（`fit.projected`）；
     * - `measured`：在**预览图**上按颜色抠出门框、拟合单应后投影得到（带 `fit` 台账）；
     * - `legacy`：2026-10-05 那套「行距 51 / 列距 32」的匀距模型（512 贴图空间的**初值**，没逐张核过）。
     *
     * 三路的 `pos` 都是**归一化**坐标，页面按同一个 16:9 框铺满，不必区分来源；
     * `source` 只影响「这张图可不可信」的判断，运行期不看它。
     */
    source: "manual" | "measured" | "legacy";
    /**
     * 拟合台账：
     * - `measured`：门对数 / 残差 / 与模型值的最大偏差 / 留一法稳定性 / 是否用了严格蓝门阈值；
     * - `manual`：`from: "config"` + 改了几个点（`edited`）+ 投影了几个（`projected` / `projectedIds`）。
     */
    fit?: {
      pairs?: number;
      rms?: number;
      maxDrift?: number;
      stability?: number;
      blueStrict?: boolean;
      from?: "config";
      edited?: number;
      projected?: number;
      projectedIds?: string[];
    };
    /** 这张图的语义锚点与出厂位置 */
    anchors: IsMapAnchor[];
  }[];
}

/** 标定覆盖：一张图的全部锚点位置（键 = `IsMapAnchor.id`，值 = 源图像素）。 */
export type IsMapAnchorPositions = Record<string, [number, number]>;

/**
 * **按尺寸**共用的那套标定：一份把「瓦片坐标 → viewBox 坐标(0~720)」的单应（或仿射）。
 *
 * ⚠️ 为什么不是「按锚点 id 的坐标表」（2026-10-31 的 bug）：同尺寸的图**锚点集各不相同**
 * （7×11 的 16 张图有 11 种不同的 `red:4.0:6.0` 组合），按 id 存的话只有恰好同名的那张会生效，
 * 用户看到的就是「保存同尺寸后别的图没变」。存**变换**才对：同尺寸 = 同一块棋盘，变换共用。
 * 仿射也用 9 个数表达（`h6=h7=0`、`h8=1`），读的时候一个分支就够。
 */
export interface IsMapSizeFit {
  /** 行主序 9 元素，输入是瓦片坐标（x=列, y=行），输出是 viewBox 坐标 */
  h: number[];
  model: "homography" | "affine";
}

export interface IsStagesFile {  kind: string;
  topicId: string;
  topicName: string;
  topicStartTs: number;
  moduleTypes: string[];
  source: Record<string, string>;
  stageCount: number;
  levelCount: number;
  variantCount: number;
  /**
   * 6 个区域（`zone_1` 玻利瓦尔肤层 … `zone_6` 源流交汇处），按序号排好。
   * 页面拿它的名字当分组标题、在详情里显示区域名与通关目标，搜索也一起匹配。
   */
  zones: IsStageZone[];
  /**
   * 主天气全量（10 种 × 早/中/晚 3 档 = 30 条）。
   * 页面用它说明「外因门槛」（黑流地脉天气）是哪个机制、游戏原文怎么写的。
   */
  weathers: IsStageWeather[];
  /**
   * 外因门槛：hiddenGroup → 天气种类。四个 `shsdgo*` 组在这里，**不受难度影响**。
   * ⚠️ 具体档位（早/中/晚各开哪一组）客户端数据里没有，所以不猜。
   */
  externalGates: IsStageExternalGate[];
  /**
   * **状态门槛**（第三类）：组名 → 玩法状态点名的装置与事件。页面单列一档
   * 「取决于玩法状态」，与「本难度不出场」严格区分。见 `IsStageStatusGate`。
   */
  statusGates: IsStageStatusGate[];
  /**
   * **同一关的另一个版本**（口径 26）：藏品 buff `change_stage` 的 `from` / `to`。
   * 列表把这些并成一行、用标题行那颗开关切（`mergeVersionRows`）。见 `IsStageLevelChange`。
   */
  levelChanges: IsStageLevelChange[];
  /**
   * «池»门控要用的 id 集合（`mimicEnemyIds` / `goldChestTrapId` / 四个箱子 id）。
   * 前端靠它判「哪些随机组是隐藏敌人组 / 金箱组」——见 `IsStageGameConst`。
   */
  gameConst: IsStageGameConst;
  /**
   * 敌人 id → 中文名。只含**这一期真正被引用到**的 id（337 条），
   * 三级来源：关卡 `overwrittenData.name` → `enemy_handbook_table` → `enemy_database` → id 本身。
   * 波次里的 SPAWN key 不一定出现在 `enemyRefs` 里，所以这份表是页面显示名字的唯一依据
   * （不必再 fetch 2.8 MB 的 `enemies.json`）。
   */
  enemyNames: Record<string, string>;
  /**
   * 敌人 id → **地位级别**（`enemy_database` 的 `enemyData.levelType`：`NORMAL` / `ELITE` / `BOSS`），
   * 页面显示成「普通 / 精英 / 领袖」。与 `enemyNames` / `enemySpeeds` **同一套 key**
   * （只收被引用到的 id，ro6 是 390 条 ≈ 11 KB）。
   *
   * ⚠️ 查不到的 id 不进来（`enemy_2133_shdopl1` 这类只存在于关卡文件里的变体）：页面就不画那枚 chip，
   * **不回落成「普通」**——那会把「空值体」的关内变体标成普通怪。抽取时已先剥变体后缀
   * （`_d` / `_2` / 尾部数字）查过基体，查不到才算真的没有。
   */
  enemyRanks: Record<string, string>;
  /**
   * 敌人 id → **图鉴编号**（`enemy_handbook_table.enemyIndex`，如 `BF0` / `SWP` / `DLD` / `B12`）。
   * 敌人表的**排序**用它：参考实现 `arknights_tool` 的 `enemy_sort_key` 按编号分成
   * 隐藏敌人（`DLD`/`FAT`/`GPN`/`THF`）> `SWP` > `BF*`（肉鸽特殊）> 其余（组内按地位级别）
   * （用户 2026-10-18：「敌人信息表的排序按照 `arknights_tool` 工具中的来」）。
   *
   * 与 `enemyRanks` 同一套 key（只收被引用到的 id，ro6 是 359 条 ≈ 10 KB）。
   * ⚠️ 关卡内变体（`enemy_2133_shdopl_lancer` 这类）**没有编号**，按参考实现的口径当第零组
   * 「普通」处理 —— 不许拿基座的编号去顶（否则排序会和参考实现对不上）。
   */
  enemyIndexes: Record<string, string>;
  /** 预置装置（`trap_*`）alias / characterKey → 中文名（全库去重后只存一份） */
  predefNames: Record<string, string>;
  /**
   * 敌人 id → **级别** → **基础四维**（`maxHp` / `atk` / `def` / `magicResistance`）。
   *
   * 关卡信息页的敌人表要显示「受难度 / 紧急 / 实托邦加成后」的数值，而页面刻意不加载
   * 2.8 MB 的 `enemies.json`（`REQ-IS-013`）。只收**被引用到的 (id, 级别) 对**：
   * 同一个敌人在不同关可能用不同级别（`enemyRefs[].level`），级别 ≥1 的记录只覆盖有变化的字段，
   * 未定义的已按 `enemies.json` 同一套口径从级别 0 继承过。
   *
   * ⚠️ 只存在于关卡文件里的 28 个 id（`enemy_2133_shdopl_lancer` 这类）**没有这一项**——
   * 它们的四维全在 `enemyRefs[].overrides` 里（`useDb: false` 的内联变体），页面用覆盖值打底。
   */
  enemyStats: Record<string, Record<string, Partial<Record<"maxHp" | "atk" | "def" | "magicResistance", number>>>>;
  /**
   * 分支基名 → 时机（口径 19）。**目前只有 `shsbox` 一族**（buff 模板 `trap_shsbox_s`：
   * 受到伤害时取相位）。内核按「全名 → 去掉 `_<数字>` 后的名字」两跳查。
   */
  branchMechanics: Record<string, IsStageBranchMechanic>;
  /**
   * **路线去重池**（口径 21）：池键 → 路线。全库 2633 条路线里只有 875 种不同形态，
   * 逐关内联要 +927 KB，收敛成「路径点 + 行为事件」再去重只 +98 KB。
   * 每关的 `routes` 是 `routeIndex → 这里的键`。
   */
  routes: Record<string, IsStageRoute>;
  /**
   * 敌人 id → **基础移速**（格/秒，**未乘**关卡倍率），只含被引用到的 id（311 条 / 约 12 KB）。
   *
   * 连续时间轴按「寻路步数 ÷ 实际移速」算每段时长，而页面刻意不加载 2.8 MB 的 `enemies.json`，
   * 所以抽一份小表。实际移速 = 这张表 × 关卡 `options.moveMultiplier`（全库恒 0.5）×
   * 难度生效的 rune 倍率（全库只有 `3-6` 紧急态的 `move_speed × 1.5`）。
   * 关卡内覆盖（`enemyRefs[].overrides.moveSpeed`）优先于它。**用户实机实测**：
   * 源石虫 `moveSpeed = 1.0` → 1 倍速下每格 ≈2 秒（即 0.5 格/秒）。
   *
   * ⚠️ 值可能是 **0**（`m_defined: true, m_value: 0` = 真的不动，如「圣徒像」）：
   * 那不是「查不到」，不能退回兜底值 0.9，否则它会凭空走起来。
   */
  enemySpeeds: Record<string, number>;
  /**
   * 敌人 id → **「待命 → 临战」的秒数**（天赋黑板 `revive.unmove_duration`）。
   *
   * 待命**不是路线上的等待**：2-3 开场那四只空值体(魔剑士)的路线里一个 `WAIT_FOR_SECONDS`
   * 都没有（全库唯一），秒数在敌人天赋上 —— ro6 只有 4 个 id 带它
   * （萨卡兹积怨者 / 恶咒者 / 魔剑士 / 组长），**全是 150 秒**，描述原文
   * 「初始处于待命状态，不进行攻击；受伤后进入临战状态」。
   *
   * ⚠️ 空值体的关内变体自己没有这一项：它伪装成谁就按**谁**的待命算（`disguiseAs` 优先），
   * 见 `isStageModel.ts::standbySecondsOf()`。
   */
  enemyStandbys: Record<string, number>;
  levels: IsStageLevel[];
}

// ---------------------------------------------------------------------------
// `public/data/is_map_preview.json`，由 `scripts/gen_is_map_preview.py` 生成
// （把客户端 `stage_mappreview` 的 512×512 方形贴图去重后拉伸成 16:9 AVIF，见 docs/adr/0024）。
// 它**不是**游戏数据抽取的产物，而是「美术资源 → 入库产物」那一步的产物，所以单独一份文件。
// ---------------------------------------------------------------------------

/**
 * 关卡地图预览的运行期索引：`stage 变体 id → public/is-map-preview/ 下的文件名`。
 *
 * 客户端每条 stage 都有自己的地图预览贴图（贴图名就是变体 id），但 105 张里有 34 张与别的
 * 变体逐字节相同（普通/紧急共用一张），去重后只入库 71 张，所以**必须查表**：
 * `ro6_e_1_1` 指向 `ro6_n_1_1.avif`，页面上普通与紧急显示的是同一张图。
 */
export interface IsMapPreviewFile {
  kind: string;
  topicId: string;
  /** 入库图的画布（16:9，现在 1024×576 —— 高于页面上的设备像素，见生成脚本的注释） */
  width: number;
  height: number;
  /** 文件格式（现在 `AVIF`：同体积下能多给 1.3~1.8 倍线性分辨率） */
  format: string;
  /** 有图的变体数（105）与文件数（71） */
  variantCount: number;
  fileCount: number;
  source: Record<string, string>;
  variants: Record<string, string>;
}

// ---------------------------------------------------------------------------
// `public/data/is_topics.json`，由 `scripts/extract_is_topics.py` 生成。
// 集成战略**六期**的「期数 + 难度分级」表：页签栏最右侧那两个下拉的数据源，
// 以后藏品信息 / 不期而遇 / 区域构造也按它取值。口径见 `docs/adr/0025` 与
// `docs/research/集成战略_难度分级与属性缩放.md`。
// ---------------------------------------------------------------------------

/**
 * 一期里的一档难度（`details.<topic>.difficulties[]` 的 NORMAL 行 + `customizeData` 的 ext 行）。
 *
 * ⚠️ **数值那一半不在数据里**：`ruleDesc` / `addDesc` 是文案（「所有敌人最大生命+30%」
 * 「每进入一个新区域…+1%」），客户端在战斗侧按 `grade` 施加。所以这里只如实收文案与元数据。
 */
export interface IsTopicDifficulty {
  grade: number;
  /** 难度文本（每期不同：第六期是「保密等级」）——**逐档**都带，与 `IsTopic.difficultyLabel` 一致 */
  name: string;
  /** 只有 N0 这类档位有的一句副标题 */
  subName: string | null;
  /** 该档的词条（游戏原文） */
  ruleDesc: string | null;
  /** 该档「每进入一个新区域」的缩放文案（游戏原文，N5 起才有） */
  addDesc: string | null;
  /** 计分系数 */
  scoreFactor: number;
  /** 源流堆栈点数 / 首领点数 */
  bpValue: number;
  bossValue: number;
  color: string | null;
  warningType: string;
  /** 解锁条件文案（`通过<保密等级·4>`），N0/N1 是 null */
  unlockText: string | null;
  canUnlockItem?: boolean;
  doMonthTask?: boolean;
  equivalentGrade?: number;
  /** 藏品开发等级名（如「半结构化」）——**藏品属性随难度变**就是靠它那一层，见 `IsTopic.relicDev` */
  relicDevLevel?: string | null;
  /** 天气档位（早期/中期/晚期）——**只有第六期有** */
  leftWeatherDesc?: string | null;
  /** ext 里的 buff 说明（源流堆栈被这一档解锁的节点） */
  buffDesc?: string[];
}

/** 并列的**模式**（不是难度档）：EASY 古堡观光 / MONTH_TEAM 月阵容 / CHALLENGE 深入调查。 */
export interface IsTopicOtherMode {
  mode: string;
  name: string | null;
  ruleDesc: string | null;
  relicDevLevel?: string | null;
}

/** 一期。 */
export interface IsTopic {
  id: string;
  name: string;
  sort: number;
  startTs: number;
  /** **难度文本**（该期 NORMAL 档位的 `name`）：保密等级 / 挑战自然 / 波涛迭起… */
  difficultyLabel: string;
  minGrade: number;
  maxGrade: number;
  grades: IsTopicDifficulty[];
  otherModes: IsTopicOtherMode[];
  /**
   * 「藏品随难度换变体」那一层（**只有 rogue_3~6 有**）：`levels` 是开发等级（0/3/6/9 → 名字），
   * `variantGroups` 是每组的「档位 → 变体 relicId」（同组内取 ≤ 当前档位的最大档那一版）。
   */
  relicDev: {
    levels: { from: number; label: string; desc: string }[];
    variantGroups: { groupId: string; rows: { grade: number; relicId: string }[] }[];
  };
}

export interface IsTopicsFile {
  kind: string;
  source: Record<string, string>;
  topicCount: number;
  topics: IsTopic[];
}

// ---------------------------------------------------------------------------
// `public/data/is_constructions.json`，由 `scripts/gen_is_constructions.mjs` 生成。
//
// 「区域构造」页的数据：**一层（区域）有哪些地图构造模板、各占多大比例、模板长什么样**。
// ⚠️ 这份**不是**游戏数据的抽取产物 —— 客户端里根本没有这张表（`modules.rogue_6.gridZone`
// 只有横幅那几块，`F1-T01` 这类模板 id 在整份 ArknightsGameData 里 0 命中），地图构造是
// 服务端按 seed 现拼的。所以它来自社区实测档案「路标档案馆」的「地图构造」页
// （`https://www.lubiao.wiki/mechanisms/map-constructions/rogue_6`），
// 区域名则由生成脚本按「层号 = 区域序号」从游戏数据 `details.rogue_6.zones` 补上。
// 口径见 `docs/adr/0028` 与 `docs/research/集成战略_区域构造_社区档案.md`。
// ---------------------------------------------------------------------------

/**
 * 一条**地图构造**：一个层内的格子布局模板（来源页叫「地图构造」，编号形如 `4.7`）。
 *
 * 形状几何（来源页画 SVG 用的那套）：
 * `viewBox` = `-12 -12 ${gridShape[0]*24} ${gridShape[1]*24}`，
 * 圆心 = `occupiedSlots × 24`，连线 = `edges`（两端都是格坐标，单位 24）。
 */
export interface IsConstruction {
  /** 模板 id（`F4-T07`）；来源页的形状表以它为键，同一模板在别的层就是别的模板 */
  templateId: string;
  /** 构造编号（`1.1` / `4.7`）：**层内排名**，由来源页那条「起点 + 险路节点」的排序规则算出 */
  code: string;
  /** 该层样本里这个构造出现了多少次 */
  count: number;
  /** 占该层样本的比例（0~1；一层内合计 1） */
  frequency: number;
  shape: IsConstructionShape;
}

/** 一条构造的格子布局（来源页形状表 `R` 里的一项，只留页面要用的字段）。 */
export interface IsConstructionShape {
  /** 来源页内部 id（`floor-4-fork` 这类），只作留档，页面不用 */
  shapeId: string;
  templateId: string;
  /** 网格尺寸 `[列, 行]`（形状表的坐标系 x 向右、y 向下） */
  gridShape: [number, number];
  /** 有节点的格子（一格里一个点；空地上没有点） */
  occupiedSlots: [number, number][];
  /** 连边（两端格都有节点；来源页已把 `excludedEdges` 折掉） */
  edges: [[number, number], [number, number]][];
  /** 起点格（页面上是黄点） */
  startSlot: [number, number];
  /** **险路节点**格（页面上是红点）；`terminalType` 说明是「险路尽头」还是「险路恶敌」 */
  terminalSlots: [number, number][];
  /**
   * 终点种类：
   *   · `danger-end` = 险路尽头（普通层：打完进下一层）
   *   · `danger-enemy` = 险路恶敌（BOSS 层）
   */
  terminalType: string;
  /**
   * 模板里**位置固定**的必出节点（形状表里的 `fixedNodes`）。
   * 目前只出现 `rogue-trader`（诡意行商）：有的构造固定给一个商店位。
   */
  fixedNodes: { slot: [number, number]; type: string }[];
  /** 乌托邦黑潭那种传送构造才有；本期的 6 层里没有 */
  utopiaPortal?: number;
}

/**
 * 一层（页面上是一个「区域」）。
 *
 * ⚠️ 「追忆」**不是第 6 层**：它是**第 4 层的另一套规则**（来源站的层名就叫 `IV追忆`，
 * 数据里那 6 项用的全是 `F4-T*` 模板），所以 `layer` 仍是 4、`remembrance: true`，
 * 页面文案是「区域 IV 追忆 · 受害者腐殖」。
 */
export interface IsConstructionFloor {
  /** 来源页的层 id：`"1"`~`"5"` 或 `"remembrance"` */
  id: string;
  /** 来源页的层标签（`I`~`V` / `追忆`），原样留档；页面文案由内核现拼 */
  label: string;
  /** 层号（= 区域序号 1~5）：`roman[layer-1]` 就是罗马数字 */
  layer: number;
  /** 是不是「追忆」那一套规则（第 4 层的变体） */
  remembrance: boolean;
  /** 对应区域（`zone_4`）与它的游戏名（受害者腐殖） */
  zoneId: string;
  zoneName: string;
  /** 这一层的样本局数（`rows[].count` 合计等于它） */
  sampleCount: number;
  /** 这一层收录的构造，按编号排好（`1.1` → `1.2` → `2.10`） */
  rows: IsConstruction[];
}

export interface IsConstructionsFile {
  kind: string;
  topicId: string;
  topicName: string;
  floorCount: number;
  /** 六层合计的构造条数（同一模板在第 4 层与追忆里各算一条，所以是 53 而不是 43） */
  constructionCount: number;
  /** 来源档案的元信息（样本数 / 更新时间），页面底部原样显示 */
  archive: {
    site: string;
    page: string;
    updatedAt: string;
    sampleCount: number;
    sourceManifestSha256: string;
  };
  source: Record<string, string>;
  /** 来源页自己报的样本排除口径（样本缺口），原样留档、不上屏 */
  exclusions: Record<string, number>;
  /** 罗马数字表（`["I"…"V"]`）：组件里不写死 */
  roman: string[];
  floors: IsConstructionFloor[];
}

// ---------------------------------------------------------------------------
// `public/data/is_encounters.json`，由 `scripts/extract_is_encounters.py` 生成。
//
// 「不期而遇」页的数据：**事件的场景 → 选项 → 结果**，外加出现层 / 可重复 / 前置。
// ⚠️ 三份来源各管一件事（详见 `docs/adr/0029`）：
//   · 事件结构（场景、每个场景提供哪些选项、选项跳到哪个场景）→ **PRTS 事件一览**的 wikitext。
//     客户端 excel 里**没有** scene→choices 的挂接关系（`RoguelikeGameChoiceData` 只有
//     `nextSceneId`，`RoguelikeGameChoiceSceneData` 连选项列表都没有），这一层只能取社区转写。
//   · 出现层 / 可重复 / 前置事件 → **路标档案馆**的逐层事件池（实测样本，快照早于 DLC1）。
//   · 文本与藏品名 → 游戏数据 `excel/roguelike_topic_table.json`。
// ---------------------------------------------------------------------------

/** 事件里的一个**选项**（PRTS 的 `{{ISEvent/choose}}`）。 */
export interface IsEncounterChoice {
  /** PRTS 的 kind：`simple` / `collection2` / `custom`（只作留档，页面不显示） */
  kind: string;
  title: string;
  /** 结果文本（`desc1`，洗掉模板标记后的游戏原文），如「失去一半目标生命上限，获得收藏品破碎噩兆」 */
  effect: string;
  /** 附注（`desc2`），如「仅在持有笼控器时出现」「随机出现以下追猎可遭遇关卡的一个」 */
  note: string;
  /** 选项跳到第几段场景（`dest`，0 起，对应 `scenes[]` 下标）；null = 到此为止 */
  dest: number | null;
  /** 选项给的藏品（`iconId` → `items[].name`），没有就是空串 */
  itemName?: string;
  /** 结构化跳转目标（PRTS 的 `[[…]]` / 路标档案馆的 `links`）：作战 / 藏品 / 关卡 */
  links: { label: string; target?: string }[];
}

/** 事件里的一段**场景**（PRTS 的 `{{ISEvent/scene}}`；它不是 excel 的 `choiceScenes`，是展示用的分段）。 */
export interface IsEncounterScene {
  /** HTML 里的分段标签（`开始` / `赶跑它` / `离开`…） */
  label: string;
  /** 事件名（同一事件的所有段同名） */
  title: string;
  description: string;
  /** 整段附注（`edesc`），如「本事件有概率在同一局探索中重复出现」 */
  note: string;
  choices: IsEncounterChoice[];
}

/** 一个**事件**（PRTS 事件一览里的一条；id 就是 PRTS 的 key，如 `bat1` / `revive`）。 */
export interface IsEncounterEvent {
  id: string;
  name: string;
  /** 节点类别：`不期而遇` / `隐藏特殊事件`（本页只收这两类） */
  classification: string;
  /** DLC1（【内容拓展·一】）新增的事件：出现层未知、页面上打「DLC1」标 */
  dlc: boolean;
  /** 不会自然出现（只能通过小八界等外部机制进入），如「安眠一隅」 */
  hidden: boolean;
  /** 可出现层（1~6）；空数组 = 未知（社区档案没收录时的兜底） */
  floors: number[];
  /**
   * 出现层从哪来：`archive` = 路标档案馆的实测事件池；`user` = **用户实机口径**
   * （DLC1 的「手术祭坛」/「制图桌」两个事件：社区档案早于 DLC1 没收录，层数由用户 2026-10-20 给的是 3/4/5）。
   */
  floorsSource: "archive" | "user";
  /** 能否在同一局重复遇到：true / false / null = 未知 */
  repeatable: boolean | null;
  /** 整条事件的附注（PRTS 的 `edesc`，如「探险者倒下后仅一次可遭遇本事件」） */
  note: string;
  /** 前置事件名（路标档案馆的 `prerequisiteEventIds` 解析成名字），空 = 无前置 */
  prerequisiteNames: string[];
  scenes: IsEncounterScene[];
}

export interface IsEncountersFile {
  kind: string;
  topicId: string;
  topicName: string;
  eventCount: number;
  dlcCount: number;
  choiceCount: number;
  archive: {
    prts: { site: string; page: string; url: string; retrievedAt: string; note: string };
    lubiao: {
      site: string;
      page: string;
      floorsUrl: string;
      eventsUrl: string;
      reviewedAt: string | null;
      note: string;
    };
  };
  source: Record<string, string>;
  /** 层 → 该层可能出现的事件 id（路标档案馆的实测池，顺序即档案顺序） */
  floors: { floor: number; zoneId: string; zoneName: string; eventIds: string[] }[];
  events: IsEncounterEvent[];
}

// ---------------------------------------------------------------------------
// `public/data/is_relics.json`，由 `scripts/extract_is_relics.py` 生成。
//
// 「藏品信息」页的数据：**一条 = 游戏内收藏品图鉴（`archiveComp.relic.relic`）的一条**。
// 图鉴共 251 条 / 8 组（组名不在 excel 里，见 `scripts/extract_is_relics.py` 的 `GROUP_NAMES`），
// 其中 245 条是 `items[].type == "RELIC"`、6 条是图鉴里也收着的支援道具（`ACTIVE_TOOL`）。
// `relics` 表另外那 105 条（分队 / 特性 / 信物 / 节点气泡）**不是收藏品**，不进这一页。
// 口径见 `docs/adr/0030`。
// ---------------------------------------------------------------------------

/** 机器参数里的一个参数（`relics[].buffs[].blackboard[]`）：一个数值，或一个字符串 id。 */
export interface IsRelicBuffParam {
  /** 参数名（`atk` / `count` / `zone` / `selector.profession` …）——引擎的叫法，页面上**不翻译** */
  key: string;
  /** 数值参数（字符串参数这一格是 0，看 `valueStr`） */
  value: number;
  /** 字符串参数（职业掩码 / 外部 id / 区域 id …）；数值参数没有这个字段 */
  valueStr?: string;
}

/**
 * 一条机器参数（`relics[].buffs[]`）。
 *
 * 页面上**原样**贴在详情最下面（用户 2026-10-2X：「将 buffs 原样显示到页面上，放在信息区最后面」）——
 * 不翻译、不合并、不排序。原因是 excel 里**没有 buff key 的字典**（全目录扫过，key 只作为
 * `buffs[].key` / `runeData.runes[].key` 的值出现），人话只有 `usage`；硬翻就是编。
 */
export interface IsRelicBuff {
  /** buff 类型（`char_attribute_mul` / `immediate_reward` / `global_buff_normal` …），图鉴 251 条共 62 种 */
  key: string;
  blackboard: IsRelicBuffParam[];
}

/** 藏品随难度换版本时的一档（`difficultyUpgradeRelicGroups` 的 `equivalentGrade` 0/3/6/9）。 */
export interface IsRelicVariantVersion {
  /** 档位门槛：0 / 3 / 6 / 9（取「≤ 当前保密等级的最大档」那一版） */
  grade: number;
  /** 那一档的 relicId（基底 / `-α` / `-β` / `-γ`） */
  id: string;
  /** 那一档的名字（带后缀，如「精选兽肉罐头-β」） */
  name: string;
  /** 那一档的效果原文（页面按当前档位显示） */
  usage: string;
  /** 那一档的机器参数：与基底**同一套 key，只改数值**（每秒回 3 / 5 / 8 / 10 点生命） */
  buffs: IsRelicBuff[];
}

/** 一条藏品。 */
export interface IsRelic {
  /** relicId（= `items` 的 id = 图鉴的 `relicId`），如 `rogue_6_relic_legacy_1` */
  id: string;
  name: string;
  /** `NORMAL` / `RARE` / `SUPER_RARE`（页面文案取 `IsRelicsFile.rarity`） */
  rarity: string;
  /** `RELIC`（收藏品）/ `ACTIVE_TOOL`（图鉴里收着的支援道具，只在第 6 组） */
  type: string;
  /** 图鉴分组（1~8，组名见 `IsRelicsFile.groups`） */
  group: number;
  /** 图鉴的**全局**流水号（`001`~`251`，跨组连续）——页面的默认排序就是它 */
  orderId: string;
  /** 组内序号 */
  sortId: number;
  /** 效果原文（`items.usage`）：这一页的**主信息** */
  usage: string;
  /** 风味文本（`items.description`），详情里的小字 */
  description: string;
  /** 可否弃置（`items.canSacrifice`）；数据保留，**页面不上屏**（游戏里那句话的语境待核） */
  canSacrifice: boolean;
  /** 图标贴图名（= `items.iconId`）；正文在 `public/<iconDir>/<icon><iconExt>` */
  icon: string;
  /** 机器参数（`relics[].buffs[]`，**原样**）：详情最下面那块，不翻译 */
  buffs: IsRelicBuff[];
  /**
   * 逐区域明细（**只有 2 条**：《去踏足》的源石锭、似曾相识棋盒的应急干员）。
   * 它们的 `usage` 只说「一定数量」，数值只在黑板上；区域名取客户端的 `zones[].name`。
   */
  detail?: { title: string; rows: { label: string; text: string }[] };
  /**
   * 「随保密等级换版本」的 13 组才有：`versions` 是 4 档（0/3/6/9）。
   * ⚠️ 39 个 `-α/-β/-γ` **不进图鉴**，所以合并进基底这一条（用户 2026-10-2X：「合并」）。
   */
  variant?: { groupId: string; versions: IsRelicVariantVersion[] };
}

export interface IsRelicsFile {
  kind: string;
  topicId: string;
  topicName: string;
  source: Record<string, string>;
  counts: {
    /** 251：一条藏品一条记录（39 个难度变体已并进基底） */
    total: number;
    relic: number;
    activeTool: number;
    variantGroupCount: number;
    variantVersionCount: number;
    /** 406：机器参数条数（图鉴口径，页面上原样贴出来的那块） */
    buffCount: number;
    /** 62：机器参数的类型种类（全表 395 条是 95 种） */
    buffKeyCount: number;
  };
  /** 稀有度三档的 order（页面按它排筛选按钮），label 是游戏内的叫法 */
  rarity: { key: string; label: string }[];
  /** 图标目录（相对 `public/`）与扩展名：页面自己拼 URL，不猜路径 */
  iconDir: string;
  iconExt: string;
  /** 8 个图鉴分组：id 与 `IsRelic.group` 对应，count 是该组条数 */
  groups: { id: number; name: string; count: number }[];
  relics: IsRelic[];
}
/**
 * 富文本术语表（`public/data/game_constants.json`）：`richTextStyles` 是标签 → CSS 颜色，
 * `termDescriptionDict` 是术语 → 悬停说明。两者都由 `richText.tokenizeRichText` 消费。
 *
 * 为什么在这里：`data.ts`（加载器）与 `RichText.vue`（渲染）都要它，跟着数据层一起搬，
 * 免得共享包反过来依赖面板的 `src/types.ts`。
 */
export interface RichTextData {
  richTextStyles: Record<string, string>;
  termDescriptionDict: Record<string, { description?: string }>;
}

