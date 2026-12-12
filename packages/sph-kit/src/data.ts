// 数据加载层：从 public/data/ 运行时 fetch，带内存缓存。
import type {
  AutochessBountiesFile,
  AutochessChoiceEffectsFile,
  AutochessEnemiesFile,
  AutochessStageImagesFile,
  AutochessStageSignaturesFile,
  BandEffectsFile,
  BandsFile,
  BondsFile,
  ChessesFile,
  EnemyMotionFile,
  EnemyOriginsFile,
  EnemiesFile,
  GarrisonsFile,
  IsMapCalibrationFile,
  IsMapPreviewFile,
  IsConstructionsFile,
  IsDpsMechanicsFile,
  IsEncountersFile,
  IsRelicsFile,
  IsStagesFile,
  IsTopicsFile,
  LevelsFile,
  MapObstaclesFile,
  ModulesFile,
  OperatorArtIndexFile,
  OperatorRosterFile,
  OperatorStatsFile,
  RangesFile,
  RichTextData,
  ScriptCharsFile,
  SkillBlackboardsFile,
  SkillsFile,
} from "./dataTypes";

const cache = new Map<string, unknown>();

async function loadJson<T>(name: string): Promise<T> {
  const hit = cache.get(name);
  if (hit !== undefined) return hit as T;
  const res = await fetch(`data/${name}.json`);
  if (!res.ok) throw new Error(`加载数据 ${name} 失败（HTTP ${res.status}）`);
  const data = (await res.json()) as T;
  cache.set(name, data);
  return data;
}

export const dataApi = {
  operators: () => loadJson<OperatorRosterFile>("operators"),
  bonds: () => loadJson<BondsFile>("autochess_bonds"),
  // 开局策略（61 条）：HUD「对局记录」把 band_* 翻成中文名与总生命（ADR-0047）
  bands: () => loadJson<BandsFile>("autochess_bands"),
  // 策略**效果**全表（74 条，`aceffect_band*`）：`skillId` 是效果 id，其中 13 条是独立
  // `BAND_SKILL`（如「不稳定要素」）不对应任何可选中策略 —— 名字只能从这张表来（ADR-0047）
  bandEffects: () => loadJson<BandEffectsFile>("autochess_band_effects"),
  chesses: () => loadJson<ChessesFile>("autochess_chesses"),
  garrisons: () => loadJson<GarrisonsFile>("autochess_garrisons"),
  autochessEnemies: () => loadJson<AutochessEnemiesFile>("autochess_enemies"),
  enemies: () => loadJson<EnemiesFile>("enemies"),
  // 敌人首次登场（推进单元 + 时间）：情报卡的「登场」区块按需加载，135 KB
  enemyOrigins: () => loadJson<EnemyOriginsFile>("enemy_origins"),
  levels: () => loadJson<LevelsFile>("autochess_levels"),
  // 集成战略 · 关卡信息（只在打开那一页时 fetch，约 1.8 MB；「数值计算」页的敌人块也复用它）
  isStages: () => loadJson<IsStagesFile>("is_stages"),
  // 集成战略 · 关卡地图预览（stage 变体 id → public/is-map-preview/*.avif，约 5 KB）
  isMapPreview: () => loadJson<IsMapPreviewFile>("is_map_preview"),
  // 集成战略 · 波次播放用的地图标定（贴图上的棋盘四角，约 20 KB）
  isMapCalibration: () => loadJson<IsMapCalibrationFile>("is_map_calibration"),
  // 集成战略 · 期数 + 难度分级（六期全收，页签栏那两个下拉的数据源，约 72 KB）
  isTopics: () => loadJson<IsTopicsFile>("is_topics"),
  // 集成战略 · 区域构造（一层的地图构造模板 + 频次，约 49 KB；来源是社区实测档案，见 docs/adr/0028）
  isConstructions: () => loadJson<IsConstructionsFile>("is_constructions"),
  // 集成战略 · 不期而遇（26 个事件的场景 → 选项 → 结果，约 47 KB；见 docs/adr/0029）
  isEncounters: () => loadJson<IsEncountersFile>("is_encounters"),
  // 集成战略 · 藏品信息（251 条收藏品 = 图鉴的 8 组，约 105 KB；图标另在 public/is-relic-icons/，见 docs/adr/0030）
  isRelics: () => loadJson<IsRelicsFile>("is_relics"),
  // 集成战略 · 数值计算用的技能黑板（935 技能 × 每档黑板 + 攻击间隔解码，约 1.4 MB）
  skillBlackboards: () => loadJson<SkillBlackboardsFile>("skill_blackboards"),
  // 集成战略 · 数值计算用的附加伤害机制表（天赋/技能的「额外造成 X%」，约 104 KB）
  isDpsMechanics: () => loadJson<IsDpsMechanicsFile>("is_dps_mechanics"),
  autochessEnemyMotion: () => loadJson<EnemyMotionFile>("autochess_enemy_motion"),
  // 卫戍协议 HUD：悬赏 / 战术特训的发牌载荷（卡面那 135 句话，ADR-0040）
  autochessBounties: () => loadJson<AutochessBountiesFile>("autochess_bounties"),
  // 卫戍协议 HUD：机变「选卡档」的档位名 + 非悬赏奖励文案（95 + 31 条，ADR-0068）
  autochessChoiceEffects: () =>
    loadJson<AutochessChoiceEffectsFile>("autochess_choice_effects"),
  // 卫戍协议 HUD：实机战场图清单（每张战场 3 个场地，910×512，见 ADR-0037 §6c）
  autochessStageImages: () => loadJson<AutochessStageImagesFile>("autochess_stage_images"),
  // 卫戍协议 HUD：每张战场「常规场地」的 32×18 灰度签名（判本局是哪张战场，ADR-0038）
  autochessStageSignatures: () =>
    loadJson<AutochessStageSignaturesFile>("autochess_stage_signatures"),
  // 手维护：地面不可通行的障碍格（游戏关卡数据没标，见 docs/research/地图_调研与落地.md §7.3）
  mapObstacles: () => loadJson<MapObstaclesFile>("map_obstacles"),
  // 生成物：按区服收窄识别口径用的书写系统表（scripts/gen_script_chars.mjs，见 docs/adr/0021）
  scriptChars: () => loadJson<ScriptCharsFile>("script_chars"),
  gameConstants: () => loadJson<RichTextData>("game_constants"),
  // 养成数值（合计约 6.2 MB）：只在打开「干员图鉴」页或「棋子」页时才 fetch
  operatorStats: () => loadJson<OperatorStatsFile>("operator_stats"),
  skills: () => loadJson<SkillsFile>("skills"),
  modules: () => loadJson<ModulesFile>("modules"),
  ranges: () => loadJson<RangesFile>("ranges"),
  // 「干员图鉴」详情页左侧那张图的索引（图本身不入库）：
  // 半身像 public/portrait/ ← scripts/gen_operator_portraits.py（页面就用它）；
  // 全身立绘 public/charart/ ← scripts/gen_operator_chararts.py（页面目前不 fetch，留作备用）
  operatorChararts: () => loadJson<OperatorArtIndexFile>("operator_chararts"),
  operatorPortraits: () => loadJson<OperatorArtIndexFile>("operator_portraits"),
};
