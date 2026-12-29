// 这个模块是从面板整块搬来的引擎，里面有一批**只在排查时手动调用**的探测 / 转储函数
// （`probe_*` / `dump_*` 的底层，命令表里只注册了其中几条）。保留它们是为了下次游戏内存结构
// 变动时能现场取证 —— 所以对「没人调用」单独放行；真正的逻辑错误仍会以其它 warning 出现。
#![allow(dead_code)]
//! 出怪识别（**只读**内存）：从游戏进程里读出「本局 15 个回合各出什么怪」。
//!
//! 为什么走内存而不是 OCR：每回合出怪是**服务端下发的结构体**（`SceneRoundEnemyData.RoundEnemy`），
//! 客户端把它整个摆进场景里，字段就四个（`enemyType` / `enemyKey` / `actionIndex` / `count` /
//! `round`）。页面上只能看到「本回合那一条」，而结构体里 15 个回合**全都在**——
//! 也就是说一次读取能拿到整局的排期，比「截图 + 认图 + 猜候选」稳得多（ADR-0042）。
//!
//! 口径（2026-11-23 实机定案，见 `docs/research/卫戍协议_出怪识别_内存取证.md`）：
//!   `RoundEnemy { class@0x00, enemyType@0x10, enemyKey(String*)@0x18, actionIndex@0x20,
//!                 count@0x24, round@0x28 }`
//!   `enemyType` 是 **1 起**下标，顺序取自数据 `specialEnemyRandomTypeDict` 的 key 序
//!   （1 SPECIAL、2 FLY、3 TIMES、4 ELEMENT、5 DOT、6 INVISIBLE、7 REFLECTION、8 CRITIC、9 REBORN）。
//!   旧的类型枚举顺序不可用。
//!
//! 读法（ADR-0208）：
//!   ① 开局 `LoadingReadyUp` 协议对象（`ProtocolRegistry` 缓存）里的 `roundEnemies`
//!      就是本局 15 回合整表（`List<AutoChessBattleRoundEnemyInfo>`），一次读全；
//!   ② 当前回合用服务端 `AutoChessBattleSceneStatus.roundEnemies@0x30` 校验它属于本局，
//!      并覆盖当前回合（链上 `SceneRoundEnemyData` 作兜底）；
//!   ③ 整局宿主没拿到时只展示当前回合权威行，不再从堆里扫同类行 / 多拍累计。
//!
//! 扫堆仍然用于定位状态对象 / 场景 / 本局信息 / 记录板（ADR-0137），但不再参与排期。
//!
//! ⚠️ **绝不写游戏内存、不注入、不挂钩子**：只有 `VirtualQueryEx` / `ReadProcessMemory` 两条只读 API。
//! ⚠️ 游戏是 High 完整性跑的，Medium 进程 `OpenProcess` 会被拒 —— 所以这条链路要求本进程是管理员
//!    （清单 `requireAdministrator` + `main.rs` 的启动闸，ADR-0182）；被拒时状态停在 `error` 并写明原因。
//! ⚠️ 偏移按客户端构建变：进局前先比一遍**构建指纹**（`build_check`，ADR-0183），明确不一致就不开扫。
//!
//! 当前回合号取自服务端 `AutoChessBattleSceneStatus.round`，HUD 只读不猜。

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// 读游戏内存的最小分块（8 MB：够大、又不至于一次分配几十 MB）。
const CHUNK: usize = 8 << 20;
/// il2cpp `String` 对象里，字符数据相对对象首址的偏移（`klass` 8 + `monitor` 8 + `length` 4）。
const STR_HEADER: u64 = 20;
/// `RoundEnemy.enemyKey` 字段相对对象首址的偏移。
const KEY_OFF: u64 = 0x18;
/// 点读节拍。
const POLL_MS: u64 = 500;
/// 「阶段截止时刻停在这么久以前」= 这个状态对象是旧的。
///
/// 一个还在打的阶段，截止时刻永远在往后走；停在 5 分钟以前的对象只可能是上一阶段 / 上一局留下来的
/// （每局都会留一份活着的，类指针也对）。注意**结算 / 结束 / 暂停**要排除：它们本来就不再有下一拍。
const STATUS_STALE_SECS: i64 = 300;
/// 游戏进程名（各区服都是这个）。
const GAME_EXE: &str = "Arknights";

/// 「enemy_」的 UTF-16LE 字节。
const NEEDLE: [u8; 12] = [b'e', 0, b'n', 0, b'e', 0, b'm', 0, b'y', 0, b'_', 0];
/// 「mode_」的 UTF-16LE 字节（`SceneGameData.modeId` / `AutoChessServiceBattleInfo.modeId` 的前缀）：
/// 同一遍扫堆顺手捞出来，就能在不进作战（出怪表还没建）时定位「本局场景数据」（ADR-0045）。
const MODE_NEEDLE: [u8; 10] = [b'm', 0, b'o', 0, b'd', 0, b'e', 0, b'_', 0];

/// `enemyType` 里「SPECIAL 特异」的下标（模块头：1 SPECIAL / 2 FLY / …）。
///
/// 只有两处语义依赖它：同一回合里「SPECIAL 串场」的行不参与类型投票（ADR-0056 §5），
/// 以及展示归一（`display_round_of`）只留主类型的行。
const SPECIAL_KIND: i32 = 1;

/// ③ 「策略」字符串前缀：`StaticScenePlayerData.bandId` 一定以它开头（ADR-0047）。
///
/// 同一个前缀在 UI 预制体名 / 活动 id 里也有，所以拿它当锚点后**还要用类名核一遍**
/// （`StaticScenePlayerData` + `index 1..=4` + `bandId` 以 `band_` 开头）。
const BAND_NEEDLE: [u8; 10] = [b'b', 0, b'a', 0, b'n', 0, b'd', 0, b'_', 0];

/// 出怪表里的一行（原样透传，语义由前端 `src/liveRounds.ts` 解释）。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveRound {
    /// `enemyKey`（敌人 id，如 `enemy_1195_sfyin`）
    pub key: String,
    /// 这一条出几只（1~5；`0` 表示这条本回合不生效）
    pub count: i32,
    /// 第几个动作（同一回合内的排期序号，前端只用来稳定排序）
    pub action: i32,
    /// `enemyType`：1 起下标（见模块头）
    #[serde(rename = "type")]
    pub kind: i32,
}

/// 一只敌人在内存里的**实测四维**（`Enemy.Attributes.m_cachedData`，Q32.32 解出来的最终值）。
///
/// **debug 专用**（`enemy_stats_start` 才开、`import.meta.env.DEV` 才上屏）：探针
/// `bc_probe auto` 已经把这条路走通过（ADR-0041 §9），这里把它搬进生产进程供 HUD 对照用。
///
/// 关键口径（2026-11-26 实测，研究文档 §12.8）：
///   · 敌**只在自己出生的那一回合被模拟**，之后对象留在内存里不再 tick —— 所以这里只收
///     「本回合首次出现的指针」且 `hp > 0` 的对象，尸体与上一局残留一概不要；
///   · 不同回合的同一只敌人倍率不同（跟着出生回合走），所以必须带上 `enemy_stats_round`；
///   · `maxHp` 读数有 ±1 抖动（定点取整），别拿它去反推倍率。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveEnemyStat {
    /// 敌人 id（`enemy_1116_liprr`）
    pub enemy_id: String,
    /// 生命上限（`Attributes[0]`）
    pub max_hp: f64,
    /// 攻击（`Attributes[1]`）
    pub atk: f64,
    /// 防御（`Attributes[2]`，不随回合缩放）
    pub def: f64,
    /// 法抗（`Attributes[3]`，不随回合缩放）
    pub res: f64,
    /// 移动速度（`Attributes.m_cachedData[6]`，最终计算值；移速加成只在这里）
    pub move_speed: f64,
    /// 攻击速度（`Attributes.m_rawData[7]`；100 为图鉴基准）
    pub attack_speed: f64,
    /// 采样时的当前生命（同 id 多只取最高那只的，用来判断"确实活着"）
    pub hp: f64,
    /// 本回合见到几只这种敌人
    pub n: u32,
    /// 对象地址（`Enemy*` 本身）。只写进 `enemy-stats/*.jsonl`，不上屏 —— 对表时要靠它把
    /// 「同一只活到下一回合」和「本回合新刷出来的」区分开（actool §12.8）。
    #[serde(skip)]
    pub ptr: u64,
}

/// **匹配成功 / 选策略**那一段能读到的「跟谁打、各自什么策略」。
///
/// 与 `Records` 分开是刻意的：这 4 份（`StaticScenePlayerData`）比本局身份对象出现得早，
/// 但**不能当成「本局身份」** —— 上一局结算后它们还活着，若拿它当身份，缓存就再也不会重扫
/// （2026-11-27 实机踩到的回归）。所以它只做「旁路展示」：不写进 `Cache`、不参与
/// `cache_valid` / `Rescan` 判定、一进对局就被 `Records` 顶掉。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveLobbyPlayer {
    /// 玩家序号（1~4）
    pub uid: i32,
    /// 昵称（读不到 = None）
    pub name: Option<String>,
    /// 策略 id（`band_*`）
    pub band: Option<String>,
}

/// 一次识别的对外状态（Rust `rounds_*` 命令与 `rounds-update` 事件共用这一份形状）。
///
/// 生命周期转换（换局 / 收尾 / 清场 / 停止）与排期冻结在 `snapshot.rs`（ADR-0213）。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    /// `idle`（没在跑 / 没找到表）· `scanning`（正在扫堆，约 2~5 s）· `live`（已经在点读）
    /// · `done`（本局结算、记录已保存，扫描自己收工；ADR-0052）· `error`
    pub phase: String,
    /// 后台线程在跑吗
    pub running: bool,
    /// 本进程是否已提权（读游戏内存的前提）
    pub elevated: bool,
    pub pid: Option<u32>,
    /// 本局场景 / 状态 / 本局信息的 class pointer（`0x...`，诊断用；每次运行都不同）
    pub class_addr: Option<String>,
    /// 服务端状态对象地址（AutoChessBattleStatusDataModel）：采样线程靠它取 Scheduler，serde(skip) 不上屏。
    #[serde(skip)]
    pub status_addr: usize,
    /// AutoChessDataCenter 地址（链上那份），采样线程靠它取 Scheduler；不上屏。
    #[serde(skip)]
    pub center_addr: usize,
    /// 扫一次花了多久（毫秒）
    pub scanned_ms: u64,
    /// 回合号 → 这一回合的出怪行（1~15）
    pub rounds: BTreeMap<u32, Vec<LiveRound>>,
    /// 这份 `rounds` 属于哪一局（`SceneGameData.stageSeed`；0 = 还没认出来）。
    /// seed 变了就解除整局表冻结；表内容本身由当前回合 auth 校验，不靠 seed。
    pub rounds_seed: i32,
    /// 排期是否已从 `AutoChessBattleSceneLoadingReadyUp.roundEnemies` 一次定稿（本局；ADR-0208）。
    /// 冻结后只有当前回合的服务端权威行可以覆盖；`serde(skip)` 不上屏。
    #[serde(skip)]
    pub rounds_frozen: bool,
    /// **战场状态**（阶段 / 回合 / 倒计时 / 各玩家 / 漏怪）。ADR-0043
    pub status: Option<LiveStatus>,
    /// **本局场景数据**（禁用的盟约 / 首领 / selfIndex）。准备阶段就有；ADR-0045
    pub scene: Option<LiveScene>,
    /// **本回合的自战排期 + 悬赏**（应出 / 额外悬赏怪 / 机变候选）。ADR-0048 §9
    pub bounty: Option<LiveBounty>,
    /// **本局战场**（两位数字，如 `"03"`；`None` = 还没读到）。
    ///
    /// 来源是服务端下发的关卡数据：`AutoChessDataCenter.battleData → AutoChessBattleDataModel
    /// → LevelData.levelId`（`Activities/ACT3AUTOCHESS/level_act3autochess_m03` 这种）。
    /// 见 `read_battle_level`。「本局页识别」只在内存这份读不到时兜底。
    pub battlefield: Option<String>,
    /// **对局记录**（每人的策略 / 每回合布阵与盟约人数 / 漏怪明细）。ADR-0047
    pub records: Option<Records>,
    /// **这一局的会话**（开始 / 结束时间 + 阶段 + 结算时落盘的 JSON）。ADR-0050
    pub session: Option<LiveSession>,
    /// **数据包与这一局的赛季对不对得上**（ADR-0187）。读时现算，不进状态机：
    /// 它只依赖「契约里的 actId」与「本会话见过的 stageId」，与扫描线程在干什么无关。
    pub season: SeasonCheck,
    /// **debug 专用**：本回合敌人的四维实测值（内存）。空 = 没开 / 不在战斗中 / 这回合还没读到。
    ///
    /// 只有 `enemy_stats_start` 被调用过（前端 `import.meta.env.DEV` 才调）并且后台采样线程
    /// 正在战斗中才会有内容；发行版永远是空数组。
    pub enemy_stats: Vec<LiveEnemyStat>,
    /// 上面那份数据属于**哪个回合**（对不上就别用：敌人倍率跟着出生回合走）。
    pub enemy_stats_round: Option<u32>,
    /// 上一次采样落在什么时刻（unix 毫秒，0 = 还没采过）—— 前端据此写「N 秒前」
    pub enemy_stats_at: u64,
    /// **匹配到人 / 选策略**那一段的 4 位玩家（昵称 + 策略）。进对局后清空（由 `Records` 接管）。
    pub lobby_players: Vec<LiveLobbyPlayer>,
    /// **一局结束过一次就 +1**（结算落盘、或扫到「已经落过盘的上一局」时）。
    ///
    /// 为什么不用 `phase == "done"` 当信号：`phase` 是个状态，可能一直是 `done`（上一局结束后
    /// 用户没点启动），这时「这一局也结束了」不会再触发一次变化，前端就漏掉一次清场
    /// （用户 2026-11-26：「打完结算了，hud 的游戏状态还显示首领战」——记录板那份 `HudRun`
    /// 因此没被清）。用一个**只增不减的计数器**，前端每看到它 +1 就清一次，幂等且不漏。
    pub ended_seq: u64,
    /// 失败原因（只有 `phase = error` 时有）
    pub error: Option<String>,
    /// 一句人话：为什么现在没数据（没开游戏 / 没进作战 / 刚换局）
    pub note: Option<String>,
}

/// 一个玩家的运行时状态（`AutoChessBattlePlayerRuntimeInfo`，服务端每拍同步）。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LivePlayer {
    /// 玩家序号（1 起；`SceneGameData.selfIndex` 指的是「自己」是哪一个，暂未读）
    pub uid: i32,
    pub hp: i32,
    /// 商店等级
    pub shop_lv: i32,
    /// 已经打完（出局）
    pub finish: bool,
    /// 在线
    pub connect: bool,
    /// `AutoChessPlayerGameStateType`
    pub state: i32,
    /// **服务端统计的「玩家对领袖伤害」**（`AutoChessBattlePlayerRuntimeInfo.bossDamage@0x34`）。
    ///
    /// 这是服务端自己给每位玩家算的对领袖总伤害（含它认为属于你的全部来源），
    /// 比「榜单前三」全、比客户端表准 —— 首领回合用它当团队合计（ADR-0204 §16）。
    pub boss_damage: i32,
}

/// 一名干员对领袖造成的伤害（`AutoChessBossDamageDataItemModel`，2026-11-24 客户端新增）。
///
/// **这是游戏自己那份排行数据**：领袖战右侧的「伤害排行」面板（对领袖伤害最高的三名干员）
/// 就是它排序后画的，所以读数与面板同源、不需要我们另算伤害。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveBossDamageRow {
    /// 玩家序号（1~4；面板上的「玩家名」）
    pub uid: i32,
    /// 棋子 id（`chessIdentifier` 整数，查 `autochess_chesses.json` 的 `identifier` 得干员）
    pub chess: i32,
    /// 对领袖造成的伤害（累计到这一拍）
    pub damage: i64,
}

/// **上行算出来的「每棋子对领袖伤害」**（ADR-0204 §9）。
///
/// 来源是客户端每帧发给服务端的 step action（协议 `341`）里 `operate == 3` 的那些
/// `[伤害, attackerInstId, damageSrc, playerIndex]`。`inst` 就是布阵里的 `chess[].inst`，
/// 所以能直接落到具体棋子 / 干员 —— 而且**不截断**（榜单只留前三），`by_src` 还能把
/// 「没有施放者的伤害」（`NOSOURCE_CHAR`）单独拎出来。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveBossHit {
    /// 打出这一击的玩家（1~4）
    pub player: i32,
    /// 棋子实例号（布阵 `chess[].inst`，同一局内唯一）
    pub inst: i32,
    /// 对领袖的累计伤害
    pub damage: i64,
    /// 命中次数
    pub hits: i64,
    /// 按伤害来源分桶：`[UNKNOWN, CHAR, TRAP, NOSOURCE_CHAR]`
    pub by_src: [i64; 4],
    /// 单次最大的一击
    pub max_hit: i32,
    /// 每击伤害直方图（16 桶，边界见 `netsniff::HIT_EDGES`）
    pub buckets: [u64; 16],
}

/// 一位玩家对领袖造成的伤害（客户端 `ScenePlayerData.bossDamageRatio@0x54`）。
///
/// 游戏只在**自己那份排行**里留前三名干员（`bossDamageList` 恒 3 条、名单还会换），
/// 但**每位玩家**的总伤害是另一格，按比例给：比例 × 领袖总生命 = 伤害。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveBossPlayerDamage {
    /// 玩家序号（1~4）
    pub uid: i32,
    /// 占**领袖总生命**的比例（0~1；0 = 没读到 / 还没打）
    pub ratio: f64,
    /// 换算成伤害（`ratio × 领袖总生命`）
    pub damage: i64,
}

/// 一次伤害事件聚合出来的「某干员打某敌人」的累计（`BattleLogger.m_logs`，ADR-0116 §6）。
///
/// 这是**逐事件**的：每个 `MODIFY_HP` 事件按 `(source charId, target enemyId)` 累加，所以能拿到
/// **所有干员**（不是榜单前三）。目标是不是首领交给前端按 `bossEnemyMap` 对 —— Rust 不猜。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveDamagePair {
    /// 出手的干员（`LogItem.source.key`，`char_*`）
    pub source: String,
    /// 挨打的目标（`LogItem.target.key`，`enemy_*`；首领 / 小怪 / 部位都在内）
    pub target: String,
    /// 累计伤害（只累 `realDelta > 0` 的 `MODIFY_HP`）
    pub damage: f64,
}

/// 一名干员**本回合的总输出**（`BattleStats.charAdvancedStats`，ADR-0116 §6）。
///
/// 键是 `charId`（`char_219_meteo` 这种），值是 `outputDamageTotal@0x20`。
/// 这是**打所有敌人**的口径（含小怪），不是「对领袖」—— 客户端没有按目标拆的输出。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveCharOutput {
    /// `LogItem` / `charAdvancedStats` 的键（`char_*`）
    pub char_id: String,
    /// 总输出（取绝对值；客户端这一格存的是负数）
    pub damage: f64,
    /// **单次最高的一击**（`charAdvancedStats.outputDamageRange@0x10`，ADR-0146）。
    ///
    /// 客户端存的是 `Vector2(min, max)`：输出按掉血的符号约定记**负数**，所以实测几乎都是
    /// `[-<最大一击>, 0]`；治疗类的正向峰值会落在 `max` 那一格。两边都取绝对值再取大的那个，
    /// 于是「这人这一回合最大的一次输出」不依赖符号约定。`0` = 还没读到 / 这一拍没数据。
    pub max_hit: f64,
    /// **按伤害类型分桶**（`charAdvancedStats.outputDamageByTypeTotal@0x38`，ADR-0136）。
    ///
    /// 槽位顺序 = `Torappu.Battle.DamageType` 的声明顺序：`NONE / PHYSICAL / MAGICAL /
    /// PURE / HEAL / ELEMENT`。客户端按这个顺序往同一个 `List<float>` 里累加，所以下标即枚举值。
    /// 空 = 这一拍没读到 / 还是空表（战斗刚开的那几拍表在、但每桶都是 0，也按空处理）。
    pub by_type: Vec<f32>,
    /// **其中来自召唤物 / 装置的伤害**（`token_*` / `trap_*` 行并回这名干员的那部分，ADR-0203）。
    ///
    /// `charAdvancedStats` 是**按实体**记的：召唤物（`token_10009_weedy_cannon` 这种）和
    /// 装置（`trap_*`）各占一行，键不是干员。`damage` 已经把这部分并进来，这里单独留一份
    /// 供悬停写「含召唤物 X」；`0` = 这名干员这一场没有召唤物 / 装置参与。
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub summon: f64,
}

/// **战场状态**：一局对局当下的「阶段 / 回合 / 倒计时 / 玩家 / 漏怪」。
///
/// 数据源是服务端每拍下发的 `AutoChessBattleSceneStatus`（整份战场状态）——
/// 客户端为了驱动界面必须整份持有它，所以这里读到的就是**游戏自己认的那个数**。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveStatus {
    /// `AutoChessGameStateType`：0 NONE / 1 LOADING / 2 SP_PREPARE / 3 PREPARE / 4 BATTLE /
    /// 5 HELP_BATTLE / 6 BOSS_BATTLE / 7 SETTLE / 8 END / 9 PAUSE / 100~104 各种 waiting / restart
    pub state: i32,
    /// 第几回合（1~15）
    pub round: i32,
    /// 这一阶段的截止时刻（**Unix 秒**，前端减当前时间就是倒计时；0 = 服务端没给）
    pub force_end: i64,
    /// 各玩家（同盟模式 4 人）
    pub players: Vec<LivePlayer>,
    /// **联防**战斗里漏掉的敌人条数（`helpBattleInfo.escapedEnemies`）
    pub escaped: i32,
    /// **自战**的本回合只数：应出 / 已杀 / 已漏（`SelfBattleRoundStatus`，找不到就全 0）
    pub self_total: i32,
    pub self_killed: i32,
    pub self_escaped: i32,
    /// **本回合击杀数**（`BattleStats.enemyStats` 里 `CounterType.HP_ZERO` 的计数之和，
    /// 排除 `isInvalidKilled`）。0 = 没读到 / 还没打完。
    ///
    /// 为什么不用 `BattleStats.killedEnemiesCnt@0x10`：那一格在卫戍模式里**从不写**（ADR-0130）。
    pub kills: i32,
    /// 本回合**漏怪数**（同一张表里 `REACH_EXIT` 之和；与 `escaped` 不是一路：
    /// `escaped` 数的是联防那场的 `escapedEnemies` 明细条数）。
    pub enemy_escaped: i32,
    /// 本回合**遭遇过的敌人计数**（`ENCOUNTER` 之和），用来给击杀数一个分母感。
    pub enemy_encountered: i32,
    /// 选中的那个对象地址（诊断用）
    pub addr: String,
    /// 这份数据是**指针链**读出来的（`AutoChessBattleSceneData`，ADR-0054）还是扫堆找出来的
    pub chain: bool,
    /// **首领回合的干员输出**（`AutoChessBattleStatusDataModel.bossDamageList`，ADR-0116）。
    ///
    /// 空 = 不是首领回合 / 还没读到；非空时 `total` 是这些行之和。
    pub boss_damage: Vec<LiveBossDamageRow>,
    /// 上面那份的伤害合计（= 全队对领袖造成的伤害）
    pub boss_total: i64,
    /// 领袖的**总生命**（`BossBattleData.bossHp` 在本回合见到的最大值；0 = 没读到）。
    ///
    /// 游戏面板的百分比 = `damage / 总生命`，所以这里取「本回合见到的最大值」当分母：
    /// `bossHp` 是**当前剩余**，只减不增，第一次读到的那一拍就接近满血。
    pub boss_hp: i32,
    /// **领袖血条**：剩余比例（`BossBattleRoundStatus.bossHpRatio@0x1c`，0~1；`-1` = 没读到）。
    ///
    /// 这一格是**服务端同步下来的血条**，和面板上每行百分比共用同一个分母；它不区分谁打的，
    /// 只回答「一共打掉了多少」，回答不了「谁打的」（ADR-0204 §4）。空/负数 = 不是首领回合。
    pub boss_hp_ratio: f32,
    /// **上行算出来的「每棋子对领袖伤害」**（ADR-0204 §9）：`operate == 3` 的 step action 累加。
    ///
    /// 与 `boss_damage`（榜单前三）互补：这份**不截断**、还带 `by_src`，能落到具体棋子。
    /// 空 = 这一回合没收到（非首领回合 / 抓包没起）。
    pub boss_hits: Vec<LiveBossHit>,
    /// **每位玩家**对领袖造成的伤害（`ScenePlayerData.bossDamageRatio`，ADR-0116 §4）。
    ///
    /// 空 = 不是首领回合 / 没读到；比例读不到时前端不画这一行。
    pub boss_players: Vec<LiveBossPlayerDamage>,
    /// **逐事件聚合的伤害对**（`m_logs`，ADR-0116 §6）：所有干员 × 所有目标。
    ///
    /// 这个客户端的 `BattleVerboseRecorder` 恒为 null（11-24 实测），逐事件日志没开，
    /// 所以**恒为空**；留着是为了老存档和将来客户端把 verbose 记录开回来。
    pub battle_pairs: Vec<LiveDamagePair>,
    /// **本回合每名干员的总输出**（`BattleStats.charAdvancedStats`，ADR-0116 §6 / ADR-0123）。
    ///
    /// 备战 / 结算期间不清空：留着**上一场**那份（`char_output_round` 会写明是哪一回合），
    /// 否则每回合备战那几十秒输出卡都整块消失（选悬赏的回合备战最长，最容易被看见）。
    pub char_output: Vec<LiveCharOutput>,
    /// `char_output` 是**哪一回合**的数（0 = 没有）。
    pub char_output_round: i32,
    /// 本场战斗的游戏时钟（秒；`BattleController.m_realPlayTime`，ADR-0160）；0 = 没读到。
    /// 实况窗输出卡的 DPS 用它做分母。
    ///
    /// ⚠️ 这是**真实秒**（`unscaledDeltaTime`）；DPS 实际用 [`Self::game_secs`]（ADR-0163）。
    pub battle_secs: f32,
    /// 本场战斗的**游戏内时长**（秒；`s_fixedPlayTime`，ADR-0163）；0 = 没读到。
    /// 实况窗输出卡的 DPS 分母。
    pub game_secs: f32,
    /// **正在看谁**（`AutoChessObModel.m_playerViewIndex`；0 = 没读到）。
    ///
    /// 视角切到队友时，客户端会把**他那一场**的统计塞进我们读的那条 `BattleStats` —— 那些行
    /// 既不是联防、也不是我的干员，属于纯粹的污染。所以 `view != self` 时干脆不更新输出表
    /// （ADR-0123 §3.7），前端也据此判断「联防」标记该不该出现。
    pub view_index: i32,
}

/// **本局场景数据**（`SceneGameData`，服务端在匹配成功那一刻就下发）。
///
/// 和 `LiveStatus` 的区别：那份是「每拍更新的战场状态」，进作战才有；这份是「这一局是怎么配的」，
/// **准备阶段就有**（2026-11-24 探针实测）—— 本局禁用的盟约、首领 / 隐藏首领、`selfIndex` 都在这儿。
/// 出怪排期（15 回合）不在这里，它要等进作战才建（ADR-0042）。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveScene {
    /// `mode_multi_abyss` 这种；HUD 现在仍写死模式，读它是为了以后按实机难度切加成
    pub mode_id: Option<String>,
    /// 本局首领（`boss_4`）
    pub boss_id: Option<String>,
    /// 隐藏首领（`boss_14`，与 `boss_id` 同名不同图）
    pub hidden_boss_id: Option<String>,
    pub stage_seed: i32,
    /// 「自己」是 4 人里的哪一个（`1..=4`）
    pub self_index: i32,
    /// 本局**禁用**的盟约（`List<string>`，10 条）
    pub banned_bonds: Vec<String>,
    /// 选中的那个对象地址（诊断用）
    pub addr: String,
}

// ---------------------------------------------------------------------------
// 悬赏 / 自战排期（ADR-0048 §9）：这一回合**真的要出哪几只**，从内存读，不按档位猜
// ---------------------------------------------------------------------------

/// 本回合排期里的一条怪（`AutoChessSelfBattleEnemyInfo` 展开后的一行）。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveBountyEnemy {
    /// 敌人 id（`enemy_9006_actoxi` 这种）
    pub enemy_id: String,
    /// 同一回合里的第几个动作（稳定排序用）
    pub action: i32,
    /// 这一条几只
    pub count: i32,
}

/// **一位玩家**因悬赏额外加来的怪（`preparationStatus[uid].effectEnemies`）。
///
/// 为什么单独一个类型：这张表是**每人一条**的，以前只挑「自己那条」用，于是「谁选的悬赏」
/// 这个信息被丢掉了。玩家序号 `uid` 来自 `AutoChessBattlePreparationStatus.uidIndex@0x10`。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveBountyPlayer {
    /// 玩家序号（1~4）
    pub uid: i32,
    /// 这一回合这位玩家因悬赏多出来的怪
    pub enemies: Vec<LiveBountyEnemy>,
}

/// 机变（选卡）的一个候选（`AutoChessBattleSpPrepareSlot` / 客户端 `ChooseStateSlot`）。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveSpOption {
    /// 候选的 id（`unit_id` 那种；`spId` 是这一轮的档位名）
    pub unit_id: String,
    pub slot_id: i32,
    pub price: i32,
}

/// 机变（选卡）里**某一位玩家选了第几张**（`AutoChessBattleSpPreparePlayer` /
/// `NChooseOneStateData.PlayerChoice`，两者都是 `{uidIndex@0x10, choice@0x14}`）。
///
/// 这就是「谁选了那张悬赏」的**直接答案** —— 以前只能拿 `preparationStatus[uid].effectEnemies`
/// 反推（只覆盖真加怪的悬赏）。`choice` 是 `options` 的下标，换算成卡 id 才用得上
/// （`enemyeffect_3_5_e` ↔ `autochess_bounties.json` 的 `key`）。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveSpPick {
    /// 玩家序号（1~4）
    pub uid: i32,
    /// 选了第几张（`options` 的下标，0 起；-1 = 这一位还没选）
    pub choice: i32,
    /// 换算出来的卡 id（下标越界 / 还没选 = None）
    pub unit_id: Option<String>,
    /// 那张卡的槽位号（换不出来 = -1）
    pub slot_id: i32,
}

/// 机变（选卡）阶段的现场（`AutoChessBattleSpPreparationInfo`，服务端那份）。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveSpPrep {
    /// 这一轮悬赏档的 id（`enemyInitial` 这种；读不到 = None）
    pub sp_id: Option<String>,
    /// 候选卡
    pub options: Vec<LiveSpOption>,
    /// 轮到第几个玩家选（`currQueueIndex`）
    pub curr: i32,
    /// 选择截止（Unix 秒）
    pub fin_ts: i64,
    /// **谁选了第几张**（按 uid 升序；空 = 还没读到时 / 这一季没有这条链）
    pub picks: Vec<LiveSpPick>,
    /// 是不是「合作选择」一张（`isCoopSelection@0x34`）
    pub coop: bool,
}

/// **本回合的自战排期 + 悬赏**（ADR-0048 §9）。
///
/// 为什么不再按「R3/4/9/11 各加几只」的档位表算：那是用户口述的**玩法规律**，不是数据。
/// 内存里有权威答案，而且比档位表细：
///   · `AutoChessBattleSceneStatus.selfBattleInfo@0x50` → `enemyInfos[]`（`enemyId` + `instIdList`）
///     = **这一回合自己这边要出的全部怪**（= 排期 Σ + 悬赏 + 悬赏小 boss，已经合并好了）；
///   · `preparationStatus@0x40.effectEnemies@0x60` → `{effectInstId, enemyId, count}`
///     = 其中**因为悬赏额外加的那几只**（含 R9 的小 boss、R11 加不加）；
///   · `specialEffects@0x68[].effectId` = 已经生效的悬赏效果 id（`enemyInitial_1` 这种）。
///
/// `enemies` 的 `count` 之和就是「应出」——前端不再猜区间。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveBounty {
    /// 本回合自战的完整排期（`selfBattleInfo.enemyInfos` 逐条展开；按 `action` 升序）
    pub enemies: Vec<LiveBountyEnemy>,
    /// Σ `enemies[].count` = **应出**（0 = 还没读到）
    pub total: i32,
    /// 其中因悬赏加的怪（`preparationStatus.effectEnemies`；客户端那份 `PrepareStateData` 不存它）
    pub extra: Vec<LiveBountyEnemy>,
    /// `extra` 那一份**读到了吗**（ADR-0057）。
    ///
    /// `true` + `extra` 空 = 本回合确实没有额外悬赏怪（表在、表是空的）；
    /// `false` = 服务端备战对象不在 / `effectEnemies` 那格对不上 —— **不许当成「没有」**。
    pub extra_known: bool,
    /// Σ `extra[].count`
    pub extra_total: i32,
    /// 已生效的悬赏效果 id（`specialEffects[].effectId`）
    pub effects: Vec<String>,
    /// **每位玩家**因悬赏额外加来的怪（`preparationStatus` 是每人一条的 List，逐条读）。
    ///
    /// 这是目前唯一能回答「**谁**选了哪个悬赏」的内存证据：悬赏卡的载荷里就带 `enemyId`
    /// （`autochess_bounties.json` 的 `enemyId`），把这里的 id 对回去就是那张卡。
    /// 只对「真的往场上加了怪」的悬赏有效 —— 纯增益类（加钱 / 加属性）不会出现在这张表里。
    /// 空 = 这一回合谁都没加怪，或者没读到（用 `extra_known` 区分「表在且空」与「没读到」）。
    pub players: Vec<LiveBountyPlayer>,
    /// 机变（选卡）现场；不在选卡阶段是 None
    pub sp: Option<LiveSpPrep>,
    /// 这份数据从哪读的：`status`（服务端整份状态）· `chain`（`AutoChessBattleSceneData` 的模块）
    pub src: String,
    /// 源对象地址（诊断用）
    pub addr: String,
    /// **本回合自战的 `enemyInstId → enemyId` 映射**（`AutoChessSelfBattleEnemyInfo.instIdList`）。
    ///
    /// 只留在 Rust 里（`#[serde(skip)]`，不上屏）：抓包 `337 SelfBattleEnemyEscapeUp` 的正文
    /// 只带 `enemyInstId`，拿它在这张表里反查才知道**漏的是哪一只**。服务端那份 `selfBattleInfo`
    /// 不在时，链上 `SelfBattleData` 的 `SelfEnemyInfo.instId@0x1C` 也会填这一份。
    #[serde(skip)]
    pub inst_enemy: BTreeMap<i32, String>,
}

// ---------------------------------------------------------------------------
// 对局会话（ADR-0050）：这一局什么时候开始、什么时候结束、现在到哪一步
// ---------------------------------------------------------------------------

/// **一局的会话**：开始 / 结束时间（Unix 秒）+ 阶段 + 结算那份 JSON 的落盘路径。
///
/// 阶段口径（用户 2026-11-25 更正）：「“准备阶段”实际指的是找到对局，确认对局信息，
/// 玩家选择策略这一段，之后进入实际对局后的阶段就用原来的名称。」
/// 所以只有 0 未开始 / 1 载入中 算**准备阶段**；进了对局之后一律**用游戏的枚举原名**
/// （2 特训备战 / 3 备战 / 4 作战 / 5 联防作战 / 6 首领战 / 7 结算 / 8 结束 / 100~104 …）。
///
/// ⚠️ 早先那版把 0/1/2/3/100~103 全并成「准备阶段」是**错的** —— `3 备战` 已经是进了对局的
/// 备战期，别改回去。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveSession {
    /// 这局什么时候开始的（Unix 秒；0 = 还没读到）
    pub started_at: i64,
    /// 什么时候结束的（Unix 秒；0 = 还没结束 —— HUD 上就不画结束时间）
    pub ended_at: i64,
    /// 准备阶段 / 特训备战 / 备战 / 作战 / 联防作战 / 首领战 / 结算 / 结束 / 阶段N
    pub phase: String,
    /// 结算时那一份 JSON 的路径（只在落盘成功后才有值）
    pub saved: Option<String>,
    /// 这一局的种子（`SceneGameData.stageSeed`；0 = 还没读到）。
    ///
    /// 用户 2026-11-26：「每局的种子也要记录」——种子是复现一局的唯一钥匙（同一张图 + 同一个
    /// 种子 = 同一套排期 / 敌方 / 禁用盟约），所以它要和记录一起落盘、也要在 HUD 上看得到。
    pub seed: i32,
}

// ---------------------------------------------------------------------------
// 对局记录（ADR-0047）：每位玩家的策略 / 每回合布阵与盟约人数 / 漏怪明细
// ---------------------------------------------------------------------------

/// 记录板上的一枚上阵单位（`CharChess` / `EquipChess` / `MagicChess` 归一成一行）。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecChess {
    /// 棋子 id（`chess_char_4_010_1` 这种；名字 / 头像前端查 `autochess_chesses.json`）
    pub id: String,
    /// 站位（`ChessPositionInfo.position` 的**原值**；表里没有这一条 = -1）。
    ///
    /// **读到就记，不过滤也不校验**（用户 2026-12-06：「position 的值记录下来，但 UI 上暂时不用体现」）
    /// —— 存档里留着游戏给的原始数字，以后换口径不必再打一局。界面**不显示这个数字**。
    ///
    /// 语义（实机 2026-12-06 那局 35 个回合核对过，ADR-0107 §2）：
    /// **正数 = 场地格子**（`(行 << 16) | 列`；普通回合行 2~4、首领回合行 17~20），
    /// **负数 = 整备区槽位**（-1 ~ -9），**0 = 没摆放**（游戏给的默认值，不算上阵）。
    /// 能不能拿来分排看 `pos_known`。
    pub pos: i32,
    /// 朝向（`ChessPositionInfo.direction` 的**原值**；表里没有这一条 = -1）。
    ///
    /// 与 `pos` 同表同条、读到就记：不过滤、不翻译，也不由 `pos` 推（ADR-0245）。
    /// 这份表可不可信仍看 `posKnown`；界面暂不使用这个值。
    pub direction: i32,
    /// 这份站位**可信**吗（`true` = 可以按 `pos > 0` 分「上阵 / 备战区」，见 `read_player_battle` 的两道自检）。
    ///
    /// `false` 时界面退回老口径「干员全画在布阵」（`splitChess`）—— 读不到就说读不到，
    /// 不拿猜测冒充上阵；`pos` 里仍是原值，只是别拿它下判断。
    pub pos_known: bool,
    /// `AutoChessItemType`：0 干员 / 1 装备 / 2 法术 / 3 装置
    pub kind: i32,
    /// 本场实例 id（`BaseChess.instId@0x10`）：**同一只棋子的唯一身份**。
    ///
    /// 去重只能按它 —— 按 `(id, pos)` 去重会把「同一张卡上两只」（例如复奏里两个卡达）
    /// 塌成一只（2026-11-24 用户实机反馈：「玩家3复奏，第二回合场上有两个卡达」只画了一个）。
    /// 读不到（0）时不做去重。
    pub inst: i32,
    /// **装在谁身上**：装备 / 法术棋子的 `inst` 若出现在某只干员的 `CharChess.equipSlots` 里，
    /// 这里就是那只干员的 `instId`（`carrierId` 是它的 chessId）；`0` = 没装，
    /// 也就是躺在**备战区**。干员自己恒为 0。
    pub carrier: i32,
    /// 载体的棋子 id（拿到名字用；`carrier = 0` 时是空串）
    pub carrier_id: String,
}

/// 一条盟约（客户端 `GarrisonBond`）。
///
/// ⚠️ **这几个键名和实义不符**（2026-11-29 用 4 份存档 1578 条核过）：客户端 `GarrisonBond`
/// 的四个字段是 `bondId / stackCnt / charCnt / isActive`，但实机读出来的 0x18 那格装的是
/// **在场人数**（1..=8，随买卖干员涨落），0x1C 那格是「人数够不够激活」的布尔 —— 26 条盟约
/// 逐条都对上 `autochess_bonds.json` 的 `activeCount`（叙拉古/谢拉格/炎 3、精准/远见 2、
/// 调和/独行 1）。真正的**层数**不在这一份里，见 ADR-0047 §3.3。
///
/// **2026-12-10 更新（2.8.01 / 11-24 构建）**：这里已经漂成六个字段 ——
/// `bondId@0x10 / charCnt@0x18 / isActive@0x1C / stackPersistCnt@0x20 / stackTmpCnt@0x24 /
/// stackCnt@0x28`（反汇编 `DataConverter.Refresh(ChessBondInfo→GarrisonBond)` 确认：
/// 0x14→0x20、0x18→0x24、两者相加→0x28）。也就是说**客户端镜像现在也带真层数**；
/// 本结构只读前三个稳定槽（0x18/0x1C/0x20），0x20 那格已经**不是** isActive 而是持久层数
/// （这里仍按 `active != 0` 读，没被界面使用）。层数的兜底来源可以接 0x20~0x28，见 ADR-0151 §3。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecBond {
    pub id: String,
    /// **在场人数**（键名沿用 `stack`；不是层数）
    pub stack: i32,
    /// **人数是否达到 `activeCount`**（0/1）
    pub chars: i32,
    /// 客户端 `0x20` 槽：11-24 构建里是 `stackPersistCnt`（持久层数）
    pub persist: i32,
    /// 客户端 `0x24` 槽：`stackTmpCnt`（本场临时层）
    pub tmp: i32,
    /// 客户端 `0x28` 槽：`stackCnt` = 持久 + 临时（游戏自己算的合计）
    pub total: i32,
    /// 客户端 `0x1C` 槽：`isActive`（人数达标布尔；界面用 `chars > 0`，这里是同一格）
    pub active: bool,
}

/// 某一拍里**一个玩家**的现场（客户端 `RunTimeScenePlayerData`）。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecBoard {
    /// 玩家序号（1 起；与 `SceneGameData.selfIndex` 同一套编号）
    pub index: i32,
    /// 昵称（`StaticScenePlayerData.playerCard.nickName`；读不到 = None）
    pub name: Option<String>,
    /// 策略（`band_*`；名字前端查 `autochess_bands.json`）
    pub band: Option<String>,
    /// **当前「指令」**（`PlayerSkillStatus.skillId`，`RunTimeScenePlayerData +0x50`，10-23 构建新增）。
    /// 用户 2026-11-28：「游戏中有道具可以换策略，还有追随者们策略每回合都会换策略」——
    /// 开局策略（band）可能被换，追随者们（`band_random`）更是**每次进休整期就换一条指令**
    /// （`gain_band_skill_from_pool_in_prep`），所以这一格要跟着回合走（见 `RecBandPoint`）。
    pub skill: Option<String>,
    pub hp: i32,
    /// 商店等级（`+0x18`，实机确认）
    pub shop_lv: i32,
    pub chess: Vec<RecChess>,
    pub bonds: Vec<RecBond>,
    /// **这位玩家还连着吗**（`RunTimeScenePlayerData.connectStateType`，枚举 `1 = ONLINE`）。
    ///
    /// 用户 2026-12-01：「第 9 回合 P2 退了，P4 是一开始就退了」—— 掉线的玩家在内存里
    /// 往往还留着一条（数据冻结），光看布阵 / 生命分不出来。这一格用来在卡上标「离线」。
    ///
    /// `None` = 这一拍**没读到**（不是「离线」）：读不到就不改标记，绝不能把读失败当成掉线。
    pub connect: Option<bool>,
    /// `connectStateType` 的**原始值**（诊断用；`-1` = 没读到）。用来实机核「掉线时到底翻成几」。
    pub connect_raw: i32,
    /// **客户端金币**（`RunTimeScenePlayerData.shopCoin`；驮兽储蓄罐金币记录用，`None` = 没读到）。
    pub coin: Option<i32>,
}

/// 一条漏怪明细（`AutoChessBattleEscapedEnemyInfo`）。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecEscape {
    pub round: i32,
    /// 算在谁头上（`ownerPlayerIndex`）
    pub owner: i32,
    pub enemy: String,
    /// 召唤物 / 装置（`isToken`）
    pub token: bool,
    /// 本场实例 id：**只用来去重**（同一只怪会被连续好几拍读到）
    #[serde(skip)]
    pub inst: i32,
}

/// 某回合、某玩家的布阵与盟约（按回合攒下来的历史，最后看到的那一拍为准）。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecRound {
    pub round: i32,
    pub chess: Vec<RecChess>,
    pub bonds: Vec<RecBond>,
    /// 这一回合的**商店等级**（`RunTimeScenePlayerData.shopLv`，最后一拍为准）。
    ///
    /// 用户 2026-11-29：「每回合第一行显示 R# / 策略 / 激活的盟约 / 商店等级」—— 商店等级
    /// 是逐回合涨的，只留一个整局最终值（`RecPlayer.shop_lv`）画不出「那回合几级商店」。
    /// 老存档没有这一格（`shopLv` 缺失），前端照实不画。
    pub shop_lv: i32,
    /// 这一回合**第一次 / 最后一次**读到的生命（`RunTimeScenePlayerData.hp`，服务端那一拍为准）。
    ///
    /// 用户 2026-12-01：「全员掉血的回合明细」—— 4 位玩家的生命每拍都在 `status.players` 里，
    /// 按回合取首末，两者之差就是这回合掉的血。`None` = 老存档 / 这一回合没读到（不画）。
    pub hp_start: Option<i32>,
    pub hp_end: Option<i32>,
    /// 这一回合**掉了几点血** = `hp_start - hp_end`（只记「少了」；没少就是 `None`）。
    ///
    /// 为什么不用服务端那张 `[uid, cost]` 表（`status+0x68`）：它**晚一拍** —— R7 读到的是 R6 的
    /// 掉血（用户 2026-12-01：「我的记录扣血在 R7/R9，实际是在 R6/R8 漏的怪」）。首末相减没有这一步。
    ///
    /// ⚠️ 生命**会变多**：用户 2026-12-01 指出「信仰搅拌机」的技能效果会把两位玩家的当前生命**对调**
    /// （那局 R5 P1 `20→27`、P3 `27→20`）。所以 `hp_end > hp_start` 是正常数据，**不是读错**；
    /// 交换出来的「−N」也只是生命变少了，不能拿来反推漏怪。
    pub hp_lost: Option<i32>,
    /// 这一回合**实际战斗时长**（秒，游戏自己的钟 `BattleController.m_realPlayTime`，ADR-0160）。
    ///
    /// 以前按 poll 0.5 s 累加墙钟（ADR-0159），量化误差 ±0.5 s、HUD 中途启动还会少算；
    /// 改成直接读游戏累计的 `m_realPlayTime` —— 读到哪一拍就是「从开打到现在」的精确值。
    /// `None` = 老存档 / 这一回合没打过（备战、结算不算）。
    ///
    /// ⚠️ 这是**真实秒**（`unscaledDeltaTime`），不跟倍速走；DPS 要用 [`Self::game_secs`]。
    pub battle_secs: Option<f32>,
    /// 这一回合**游戏内战斗时长**（秒，`BattleController` 静态字段 `s_fixedPlayTime`，ADR-0163）。
    ///
    /// 每帧按固定步长累加，倍速下走得快；DPS = 伤害 ÷ 这个值才是游戏内口径。
    /// `None` = 老存档 / 这一回合没读到游戏钟。
    pub game_secs: Option<f32>,
}

/// 策略 / 指令的**一个变化点**（用户 2026-11-28）。
///
/// 昵称与**初始**策略是整局不变的常量（存一份就够），但局内策略会变：
/// 道具能换，`band_random`（追随者们）每次进休整期换一条「指令」。所以这里按回合记**变化点**
/// —— 只有变了才追加一条，界面写成 `阿米娅 → R6 歌利亚`，不重复每回合的同一个值。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecBandPoint {
    /// 从第几回合起是这个值（1~15）
    pub round: i32,
    /// 策略 id（`band_*`）；这一拍没读到就是 null
    pub band: Option<String>,
    /// 当前指令（`PlayerSkillStatus.skillId`）；没有指令（或没读到）就是 null
    pub skill: Option<String>,
}

/// 把「(回合, 策略, 指令)」压成**变化点**：只有变了才记一条（用户 2026-11-28）。
///
/// 语义要点：
/// · 某一回合读到 `None`（这一拍没读到）**不算变化** —— 沿用上一次读到的值，
///   否则两拍之间的抖动会写出「策略变成空」这种假变化；
/// · 第一次读到的值就是初始策略；
/// · 同一回合里被后面那一拍纠正过（`absorb` 里是按回合覆盖的），这里只看每回合的最终值。
fn band_points_of(
    by_round: impl IntoIterator<Item = (i32, Option<String>, Option<String>)>,
) -> Vec<RecBandPoint> {
    let mut out: Vec<RecBandPoint> = Vec::new();
    let mut last_band: Option<String> = None;
    let mut last_skill: Option<String> = None;
    for (round, band, skill) in by_round {
        let band_changed = band.is_some() && band != last_band;
        let skill_changed = skill.is_some() && skill != last_skill;
        if !band_changed && !skill_changed {
            continue;
        }
        if band_changed {
            last_band = band;
        }
        if skill_changed {
            last_skill = skill;
        }
        out.push(RecBandPoint {
            round,
            band: last_band.clone(),
            skill: last_skill.clone(),
        });
    }
    out
}

/// 一个玩家的一整局记录。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecPlayer {
    pub index: i32,
    pub name: Option<String>,
    pub band: Option<String>,
    pub hp: i32,
    pub shop_lv: i32,
    /// 当前这一拍的布阵（不改写历史）
    pub chess: Vec<RecChess>,
    pub bonds: Vec<RecBond>,
    /// 每回合的布阵 / 盟约（按回合升序）
    pub rounds: Vec<RecRound>,
    /// **策略 / 指令的变化点**（按回合升序；第一项就是初始策略）。见 `RecBandPoint`。
    pub bands: Vec<RecBandPoint>,
    /// 这个人漏掉的怪（按回合升序）
    pub escaped: Vec<RecEscape>,
    /// **自己（本机）每一回合自战漏掉的只数**（`SelfBattleRoundStatus.enemyEscapedCnt`）。
    ///
    /// 用户 2026-11-30：「我要的是自己漏的怪的」——`helpBattleInfo.escapedEnemies` 只有联防那场，
    /// 自己作战漏的不在里面。这一格只有本人有（别人的场次本机不模拟），按回合记最大值。
    pub self_leaks: Vec<RecSelfLeak>,
    /// 这个人现在**还连着吗**（`connectStateType`；`None` = 老存档 / 没读到）。
    pub online: Option<bool>,
    /// 第一次看到这个人**掉线**的回合（没掉线 = `None`）。
    ///
    /// 用户 2026-12-01：「第 9 回合 P2 退了，P4 是一开始就退了」—— 掉线的人在内存里
    /// 往往还留着一条（托管继续），卡上标 `R9 离线` / `开局没连上`，不再拿空卡片让人猜。
    pub offline_at: Option<i32>,
}

/// 一回合的自战漏怪：`count` = 只数，`escapes` = **每一只是什么**。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecSelfLeak {
    pub round: i32,
    pub count: i32,
    /// 这一回合自己作战漏掉的**每一只**（抓包一条 `337` 记一条）。
    ///
    /// 用户 2026-12-01：「自战漏只有数量，没有明细，还不如之前」—— `337` 正文里带
    /// `enemyInstId`，用同一回合 `selfBattleInfo` 的 `instIdList`（应出）反查就是敌人 id；
    /// 服务端那份不在时退回链上 `SelfBattleData`。反查不到时 `enemy` 空串，**数量照旧算**。
    pub escapes: Vec<RecSelfEscape>,
}

/// 自己作战漏掉的一只（一条 `337` = 一只）。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecSelfEscape {
    /// 敌人 id（反查不到 = 空串）
    pub enemy: String,
    /// `enemyInstId`（0 = 正文没解出来）
    pub inst: i32,
    /// 召唤物 / 装置（正文最后一字节）
    pub token: bool,
}

/// 一条「**谁**因悬赏多了什么怪」（对局记录里的「悬赏归属」）。
///
/// 用户 2026-11-26：「谁选择了那个悬赏可以读到吗，如果可以，需要记录在对局记录中。」
///
/// 内存里没有「某玩家选了第几张卡」这种直接字段，但 `preparationStatus` 是**每人一条**的，
/// 每条带 `effectEnemies`（这一位因悬赏额外加来的怪），而悬赏卡的载荷里就带 `enemyId`
/// （`autochess_bounties.json`）—— 两边一对就是「谁选了哪张」。所以这里记的是**反推出的归属**，
/// 只覆盖「真的往场上加了怪」的悬赏（纯增益类读不到，别当成没选）。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecBounty {
    pub round: i32,
    /// 归属玩家序号（1~4；= 选了这张悬赏的那个人）
    pub owner: i32,
    pub enemy_id: String,
    pub count: i32,
}

/// 一条「**某位玩家在某个悬赏档里选了第几张**」（**直接答案**，不是反推）。
///
/// 来源：机变阶段的 `specialPreparation@0x38.playersQueue`（服务端）或
/// `spPrepareStateData` 模块的 `NChooseOneStateData.playerQueue`（客户端副本）——
/// 两者都是 `{uidIndex@0x10, choice@0x14}`，`choice` 是候选列表的下标。
/// 与 `RecBounty`（反推的「因悬赏多了什么怪」）**互补**：这条能覆盖纯增益类悬赏，
/// 但只有「选的时候 HUD 正好在跑」才记得到。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecPick {
    pub round: i32,
    /// 玩家序号（1~4）
    pub owner: i32,
    /// 选中的卡 id（`enemyeffect_3_5_e`，与 `autochess_bounties.json` 的 `key` 同源）
    pub unit_id: String,
    /// 那张卡的槽位号
    pub slot: i32,
}

/// 本机玩家的一次「把道具装到干员身上」事件（`Records.itemUses`，ADR-0225）。
///
/// 来源：本机上行 `UseEquipUp`（323）—— `equipChessInstId` 是道具实例、`charChessInstId`
/// 是目标干员实例。这里只记**原始事件 + 解析出的棋子 id**：是不是消耗型、要不要显示目标，
/// 由前端按静态数据判（`trapDuration === 0` / 只给 4 个道具显示目标）。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecItemUse {
    /// 使用时的回合号（1~15；回合号没读到的那一拍不记）
    pub round: i32,
    /// 道具棋子 id（`chess_item_*`）
    pub item: String,
    /// 目标干员棋子 id（`chess_char_*`；没解析到 = 空串）
    pub target: String,
    /// 道具实例 id（323 的 `equipChessInstId`）
    pub item_inst: i32,
    /// 目标干员实例 id（323 的 `charChessInstId`）
    pub target_inst: i32,
    /// 使用前**客户端金币**（`RunTimeScenePlayerData.shopCoin`；`None` = 没读到 / 同拍多条不分摊）
    pub coin_before: Option<i32>,
    /// 使用后**客户端金币**（第一次观察到金币变化时的值；`None` = 未确认）。
    /// 只给前端按道具判（驮兽储蓄罐看 1~6 的差）；这里不挑道具、不校验金额。
    pub coin_after: Option<i32>,
}

/// 商店一个货位的原值（`Records.shopRefreshes[].goods[]`，ADR-0232）。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecShopGood {
    /// 货位（`StoreGoodInfo.slotId`，0 起）
    pub slot: i32,
    /// 数字 `chessIdentifier`（前端按 `identifier` 查 `charChesses + trapChesses`）
    pub chess: i32,
    pub price: i32,
    pub frozen: bool,
}

/// 商店的一版（`round + refreshSeq`；`Records.shopRefreshes` 的元素，ADR-0232）。
///
/// 服务端 `306 PreparationStatusDn` / `354` / 302 整帧扫描的 `store` 原值；
/// 只有新的 `(round, seq)` 才记一条。`refreshSeq` 是版本号（特殊商店切换也会变）。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecShopRefresh {
    pub round: i32,
    /// `StoreInfo.refreshSeq`
    pub seq: i32,
    pub level: i32,
    pub coin: i32,
    pub upgrade_price: i32,
    pub refresh_price: i32,
    /// 协议 `isSpecialGoods` 的枚举原值
    pub goods_type: i32,
    pub free_refresh_cnt: i32,
    pub special_refresh: bool,
    pub goods: Vec<RecShopGood>,
}

/// 一次**成功**的本机买入（`Records.shopBuys` 的元素，ADR-0232）。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecShopBuy {
    pub round: i32,
    /// 下单时那一版商店的 `refreshSeq`
    pub seq: i32,
    pub slot: i32,
    pub is_special: bool,
    /// 被买走的棋子（数字 `chessIdentifier`）
    pub chess: i32,
    /// 标价（下单那一版 `goods[].price`）
    pub price: i32,
}

/// 一次本机**卖出干员**（`Records.shopSells` 的元素，ADR-0232）。
///
/// 来源是上行 `325 DestroyChessUp` 且 `chessType == CHAR`；`price` 是服务端给的 `soldPrice`。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecShopSell {
    pub round: i32,
    pub seq: i32,
    /// 卖掉的棋子实例
    pub inst: i32,
    /// 干员的数字 `chessIdentifier`
    pub chess: i32,
    pub price: i32,
}

/// **首领回合里一名干员对领袖造成的伤害**（`Records.bossDamage` 的元素，ADR-0116）。
///
/// 来源是游戏自己的排行数据（`AutoChessBattleStatusDataModel.bossDamageList`），
/// 与领袖战右侧那块面板同源；`chess` 是 `chessIdentifier` 整数（查 `autochess_chesses.json`
/// 的 `identifier` 得干员名 / 头像）。百分比在界面侧用同回合的 `bossHp` 算。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecBossDamage {
    /// 第几回合（14 最终攻势 / 15 隐秘核心）
    pub round: i32,
    /// 玩家序号（1~4）
    pub owner: i32,
    /// 棋子 id（`chessIdentifier`）
    pub chess: i32,
    /// 对领袖造成的伤害（整回合累计）
    pub damage: i64,
}

/// **首领回合里「某棋子实例」对领袖造成的伤害**（`Records.bossHits` 的元素，ADR-0204 §17）。
///
/// 来源是客户端上行 `341`（每一下领袖伤害都带 `attackerInstId`）—— 与榜单前三互补：**不截断**，
/// 而且能落到具体棋子（`inst` 与布阵 `chess[].inst` 同一套编号）。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecBossHit {
    pub round: i32,
    /// 打出这一击的玩家序号（1~4）
    pub player: i32,
    /// 棋子实例号（布阵 `chess[].inst`）
    pub inst: i32,
    /// 对领袖的累计伤害（整回合）
    pub damage: i64,
    /// 命中次数
    pub hits: i64,
    /// 单次最高
    pub max_hit: i32,
}

/// **某个首领回合的领袖总生命**（百分比的分母；`Records.bossHp` 的元素）。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecBossHp {
    pub round: i32,
    /// 本回合见到的 `BossBattleData.bossHp` 最大值
    pub hp: i32,
    /// 本回合读到过的最低**剩余**比例（0~1；`None` = 没读到 / 老存档）。
    ///
    /// 只留档，界面不画（ADR-0223）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ratio: Option<f32>,
}

/// **首领回合服务端按玩家统计的对领袖伤害**（`LivePlayer.bossDamage`，ADR-0204 §16 / ADR-0223）。
///
/// 只留档，界面不画；空 = 老存档 / 没读到。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecBossServerDamage {
    pub round: i32,
    /// 玩家序号（1~4）
    pub owner: i32,
    /// 服务端统计的对领袖总伤害
    pub damage: i64,
}

/// **某个首领回合里一位玩家对领袖造成的伤害**（`Records.bossPlayers` 的元素）。
///
/// 游戏只给比例（`ScenePlayerData.bossDamageRatio`），伤害 = 比例 × 领袖总生命。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecBossPlayerDamage {
    pub round: i32,
    /// 玩家序号（1~4）
    pub owner: i32,
    /// 占领袖总生命的比例（0~1）
    pub ratio: f64,
    /// 换算成伤害
    pub damage: i64,
}

/// **一次伤害聚合**（`Records.damagePairs` 的元素，ADR-0116 §6）。
///
/// 来源是逐事件的 `BattleLogger.m_logs`（`MODIFY_HP`），所以**每个干员都有**，不是榜单前三。
/// 目标是不是首领由前端按 `bossEnemyMap` 对；Rust 不猜。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecDamagePair {
    pub round: i32,
    /// 出手干员（`char_*`）
    pub source: String,
    /// 目标（`enemy_*`）
    pub target: String,
    pub damage: f64,
}

/// **单次最高的一击**（`CharAdvancedStats.outputDamageRange`，ADR-0146）。
///
/// `skip_serializing_if` 用它是为了老存档同形：没读到 / 老版本没这一格时不写进 JSON，
/// 前端读到的就是 `undefined`，不必区分「0 点伤害」和「没读到」。
fn is_zero_f64(v: &f64) -> bool {
    *v == 0.0
}

/// **一名干员某回合的总输出**（`Records.charOutput` 的元素，ADR-0116 §6）。
///
/// 来源是 `BattleStats.charAdvancedStats`（客户端自己算的「打所有敌人」的累计），
/// 与 `bossDamage`（榜单前三、只算对领袖）互补：这份覆盖**所有出过力的干员**。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecCharOutput {
    pub round: i32,
    /// 干员（`char_*`）
    pub char_id: String,
    /// 总输出（含小怪；客户端存负数，这里取绝对值）
    pub damage: f64,
    /// **单次最高的一击**（`charAdvancedStats.outputDamageRange`，ADR-0146）；`0` = 没读到
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub max_hit: f64,
    /// **按伤害类型分桶**（`charAdvancedStats.outputDamageByTypeTotal`，ADR-0136）。
    ///
    /// 槽位顺序 = `DamageType`：`NONE / PHYSICAL / MAGICAL / PURE / HEAL / ELEMENT`。
    /// 空数组 = 这一回合没读到分桶（老存档 / 战斗刚开的那几拍）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub by_type: Vec<f32>,
    /// **其中来自召唤物 / 装置的伤害**（ADR-0203）：与 [`LiveCharOutput::summon`] 同一口径。
    /// 老存档没有这一格 → `undefined`，界面按 0 处理。
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub summon: f64,
}

/// **对局记录本**（`hud-records` / 记录板都读这一份）。
///
/// 为什么记在 Rust 里而不是前端：HUD 是**多个窗口**（记录板 + 5 个浮窗），每个窗口一份独立
/// 的 JS 上下文，浮窗还只在第一次显示时才订阅事件 —— 谁先打开谁后打开会攒出不同的历史。
/// 只有推内存点读循环的这一侧能给出同一份记录（ADR-0047）。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Records {
    /// 「自己」是 4 人里的哪一个（`SceneGameData.selfIndex`；0 = 还没读到）
    pub self_index: i32,
    pub players: Vec<RecPlayer>,
    /// 整局的漏怪流水（按回合升序）
    pub escapes: Vec<RecEscape>,
    /// 整局的**悬赏归属**流水（按回合升序；谁因悬赏多了什么怪）
    pub bounties: Vec<RecBounty>,
    /// 整局的**选卡流水**（按回合升序；谁在悬赏档里选了第几张 —— 直接读出来的）
    pub picks: Vec<RecPick>,
    /// **本机玩家把道具装到干员身上的流水**（上行 323，ADR-0225；按回合升序）。
    ///
    /// 老存档没有这一格 → `None`；新局即使没有一条也写 `[]`（前端据此区分「没记录」与「没使用」）。
    pub item_uses: Vec<RecItemUse>,
    /// **每次商店刷新的整版货物**（306 / 354 的 `store`，ADR-0232；按回合 / `refreshSeq` 升序）。
    ///
    /// 只在首次看到新的 `(round, refreshSeq)` 时记一条；同一刷新的后续状态（买完少一格、
    /// 冻结、升级）不覆盖它。老存档没有这一格 → `None`；新局空也写 `[]`。
    pub shop_refreshes: Vec<RecShopRefresh>,
    /// **本机玩家的成功买入**（317 + 354 确认，ADR-0232；按回合 / `refreshSeq` 升序）。
    ///
    /// `chess` 是数字 `chessIdentifier`；`price` 是下单那一版 `goods[].price`。
    /// 老存档没有这一格 → `None`；新局空也写 `[]`。
    pub shop_buys: Vec<RecShopBuy>,
    /// **本机玩家的干员卖出**（325 且 `chessType == CHAR`，ADR-0232）。
    ///
    /// 只记卖出干员；装备 / 法术 / 装置的销毁不是卖出，不进这一段。
    /// 老存档没有这一格 → `None`；新局空也写 `[]`。
    pub shop_sells: Vec<RecShopSell>,
    /// **每回合每人的盟约层数**（服务端 `AutoChessBattlePreparationStatus.bonds`）。
    ///
    /// 为什么单独一张表、而不是塞进 `players[].rounds[].bonds`：那份 `bonds` 来自**客户端**
    /// `GarrisonBond`，只有人数、没有层数（ADR-0047 §3.3）；层数是服务端按人按回合给的另一份，
    /// 而且它的 id 是**数字** `bondIdentifier`（1..=26），要由前端用 `autochess_bonds.json`
    /// 的 `identifier` 翻成 `yanShip` 这种字符串。放在这里两边都不改口径。
    pub bond_layers: Vec<RecBondLayer>,
    /// **首领回合每名干员对领袖造成的伤害**（ADR-0116；按回合升序，同回合按伤害从高到低）。
    ///
    /// 只覆盖首领回合（14 最终攻势 / 15 隐秘核心）—— 游戏只在领袖战里维护这份列表。
    /// **游戏这份列表恒为前 3 名**（名单会随伤害排名换人），所以这里只留**最后一拍**的榜单；
    /// 全量干员伤害客户端没有，别拿"曾上榜"的行当全量。
    pub boss_damage: Vec<RecBossDamage>,
    /// **首领回合的领袖总生命**（`boss_damage` 的百分比分母）。
    pub boss_hp: Vec<RecBossHp>,
    /// **首领回合「每棋子实例」的对领袖伤害**（上行 `341`，ADR-0204 §17）。
    ///
    /// 与 `boss_damage`（榜单前三）互补：这份不截断，能落到具体棋子与实例；
    /// 记录页「我方输出」默认就显示这一份。
    pub boss_hits: Vec<RecBossHit>,
    /// **首领回合每位玩家对领袖造成的伤害**（`ScenePlayerData.bossDamageRatio`，ADR-0116 §4）。
    pub boss_players: Vec<RecBossPlayerDamage>,
    /// **首领回合服务端按玩家统计的对领袖伤害**（`LivePlayer.bossDamage`，ADR-0204 §16 / ADR-0223）。
    pub boss_server_damage: Vec<RecBossServerDamage>,
    /// **逐事件的伤害聚合**（`BattleLogger.m_logs`，ADR-0116 §6）：回合 / 干员 / 目标 / 伤害。
    ///
    /// 与 `bossDamage`（榜单前三）互补：这份是**所有干员**，目标含首领与小怪。
    pub damage_pairs: Vec<RecDamagePair>,
    /// **每回合每名干员的总输出**（`BattleStats.charAdvancedStats`，ADR-0116 §6）。
    ///
    /// 与 `bossDamage` 互补：榜单只有前三名，这份是**所有出过力的干员**，口径是「打所有敌人」。
    pub char_output: Vec<RecCharOutput>,
    /// **每回合联防**（ADR-0218）：漏怪池 / 联防中再次漏掉 / 每位玩家实际兜掉的只数。
    ///
    /// 老存档没有这一格 → 记录页「兜」列显示 —。
    pub help_battles: Vec<RecHelpBattle>,
    /// **本局获得的奖杯**（按对局结束状态查表推断，ADR-0206）；`None` = 没读到 / 推不出来。
    pub trophy: Option<i32>,
    /// **本局怎么结束的**（ADR-0174）：结算那一拍的 `settleState` + 逐首领死活；`None` = 没读到 / 中途退出。
    pub settle: Option<RecSettle>,
    /// **结算时每位玩家拿到的称号**（ADR-0192）：`AutoChessSettleGameTeamViewModel.playerCardList`
    /// 里每张名片的 `titleList`。空数组 = 没读到（老存档没有这一格）。
    ///
    /// 存的是客户端图标 id（`comment_icon_1_0`），中文名 / 维度 / 档位由前端 `titleCatalog.ts` 翻。
    pub titles: Vec<RecTitle>,
}

/// 一场联防（`Records.helpBattles` 的元素，ADR-0218）。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecHelpBattle {
    /// 第几回合
    pub round: i32,
    /// 这一场联防的**漏怪池**总数（`HelpBattleRoundStatus.enemyCntInTotal`；0 = 没读到）
    pub pool: i32,
    /// 联防中**再次漏掉**的只数（上行 `369`）
    pub escaped: i32,
    /// **实际兜掉**的只数，按击杀玩家聚合（`killedByPlayer`）
    pub kills: Vec<RecHelpKill>,
}

/// 联防里一位玩家实际兜掉的只数（`RecHelpBattle.kills` 的元素）。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecHelpKill {
    /// 玩家序号（1~4）
    pub player: i32,
    pub count: i32,
}

/// 一位玩家的一条结算称号（`Records.titles` 的元素，ADR-0192）。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecTitle {
    /// 玩家序号（1~4；`0` = 名片上的 `position` 不可信）
    pub owner: i32,
    /// 玩家 uid（结算名片原值；按它对回玩家，比 `position` 稳）
    pub uid: String,
    /// 客户端图标 id（`comment_icon_1_0`）
    pub pic: String,
}

/// 一局的**结算结果**（ADR-0174）。
///
/// 来源是结算那一拍的两份同构数据：客户端 `SettleData`（`sd+0x60 → +0x18`）或服务端
/// `status+0x70 settleBattleResult`。`bossSettleRecords` 每条一个首领（R14 最终攻势 / R15 隐秘核心），
/// 所以「R14 过没过、R15 过没过」不用推算。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecSettle {
    /// 读到这份结果的回合（`status.round`；提前阵亡 = 死在哪一回合）
    pub round: i32,
    /// `settleState`：`0 FAILED` / `1 SUCCESS`（`None` = 没读到）
    pub state: Option<i32>,
    /// 逐首领死活（`bossSettleRecords`；提前阵亡时为空）
    pub bosses: Vec<RecSettleBoss>,
    /// 归好的结论：`hideWin` / `hideFail` / `normWin` / `normFail` / `earlyFail` / `unknown`
    pub kind: String,
}

/// 一个首领的结算记录（`bossSettleRecords` 的一条）。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecSettleBoss {
    /// `boss_4` / `boss_9`（读不到 = 空串，界面不画名字）
    pub boss_id: String,
    /// 打死了没有（`isDead`）
    pub dead: bool,
    /// 是不是隐秘核心那个（`isHiddenBoss`）
    pub hidden: bool,
}

/// 某回合某人的**一条盟约层数**（服务端那份；`bond_layers` 的元素）。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecBondLayer {
    pub round: i32,
    /// 玩家序号（1~4）
    pub owner: i32,
    /// 服务端 `bondIdentifier`（1..=26；查 `autochess_bonds.json` 的 `identifier`）
    pub ident: i32,
    /// **持久层数**（`stackCnt`；整局只增不减）
    pub layer: i32,
    /// 本场临时层（`stackTmpCnt`；备战期 0）
    pub tmp: i32,
    /// 在场人数（`charCnt`）
    pub chars: i32,
    /// 服务端 `isActive`
    pub active: bool,
}

// ---------------------------------------------------------------------------
// 全局状态（后台线程与命令共用）
// ---------------------------------------------------------------------------

static STATE: OnceLock<Mutex<Snapshot>> = OnceLock::new();
/// 后台线程的生命周期计数：`start` / `stop` 各 +1，线程发现自己的值过期就退出。
static EPOCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// 下一次 `start` 要不要强制重扫（丢掉缓存）。`rounds_start(force = true)` 就是它。
static FORCE_SCAN: AtomicBool = AtomicBool::new(false);
/// **已经为哪一局收过工**（`SceneGameData.stageSeed`；0 = 还没收过）。
///
/// 为什么要它：结算落盘后那次 `Poll::Done` 会把线程停掉，前端把按钮写回「启动」。
/// 这时如果又点了「启动」（**我的看守脚本就这么干过：每 16 s 点一次**），
/// 会重新扫到**同一局**的 `state=7` → 又判定「结算」→ 又收工 → 又点…… 用户看到的就是
/// 「一直在跳结算」（2026-11-25 19:12~19:16 实测）。
/// 现在同一局只收一次工；再来就正常点读、不跳「结算」，也不重复落盘。
static DONE_SEED: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

/// **本局开赛时刻**（unix 秒；0 = 还不知道）。
///
/// 为什么需要它（`docs/adr/0072`）：上一局结算后，`AutoChessBattleSceneStatus` 对象**一直活着**，
/// 类指针也对、`state=7 round=15`。新一局的 `300` 到了之后，扫描会把它当成「本局身份」采用 ——
/// 于是准备阶段显示「第 15 回合 · 结算」、出怪卡片是上一批，结算落盘还每 500 ms 重试一次
/// （2026-12-03 06:07 实机）。判据只能是时间：状态对象的阶段截止时刻早于本局开赛 = 不是本局的。
///
/// 时刻取自 `netsniff::scene_at()`（采集端进局写 `scene.json`、结束删），所以**重启 HUD / 中途接管
/// 都不会错**：文件在 = 这是那一局的起点，文件不在就不设水位线。
static MATCH_START_AT: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
/// 早于开赛时刻多久仍然算本局（只给「300 落盘比场景晚几秒」这种边界留余量）。
///
/// **不能给大**：快速再匹配时，上一局结算屏可能只比新一局的 `300` 早几秒 —— 给 120 s 就会把
/// 那张「15 · 结算」又放进来，等于没修（2026-12-03 06:07 那局就是这样）。本局第一拍的
/// `force_end` 一定晚于开赛（它是「这一阶段还剩多久」），所以 2 s 足够。
const MATCH_START_GRACE_SECS: i64 = 2;
/// 新局开始后多久之内，出现「结算 / 结束」状态一律判为上一局的（`force_end` 没写时的兜底）。
const NEW_MATCH_SETTLE_GUARD_SECS: i64 = 300;
/// 结算时「记录是空的 → 不落盘」这条日志上一次的 `startedAt`（限流：同一局只写一行）。
static LAST_EMPTY_SETTLE: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

/// 这个线程还被需要吗。
fn alive(my_epoch: u64) -> bool {
    EPOCH.load(Ordering::SeqCst) == my_epoch
}

fn state() -> &'static Mutex<Snapshot> {
    STATE.get_or_init(|| {
        Mutex::new(Snapshot {
            phase: "idle".into(),
            elevated: elevated(),
            ..Default::default()
        })
    })
}

fn with_state<R>(f: impl FnOnce(&mut Snapshot) -> R) -> R {
    let mut s = state().lock().unwrap();
    f(&mut s)
}

/// 当前这一拍读到的对局阶段（`AutoChessGameStateType`；没有就是 `None`）。
///
/// 给网络旁路的自动编排用（ADR-0060）：它比 `snapshot_now()` 便宜得多 —— 后者要 clone 整份
/// 排期（几 MB，每 1.5 s 一次），这个只取一个数。
///
/// **锁被 poison 时返回 `None`，不 `unwrap()`**：worker 里任何一次 panic 都会让这把锁永久
/// poison，`unwrap()` 会把编排线程也一起弄死（那样「自动开扫」就再也不工作了，而且 stderr 被
/// `CREATE_NO_WINDOW` 丢掉、一点痕迹都没有）。`None` 的语义正好是「没有更好的证据」。
pub fn live_state() -> Option<i32> {
    state()
        .lock()
        .ok()?
        .status
        .as_ref()
        .map(|s| s.state)
}

/// 当前快照（命令与探针都走它）。
pub fn snapshot_now() -> Snapshot {
    let mut snap = state().lock().unwrap().clone();
    // 赛季闸（ADR-0187）读时现算：它只看契约与抓包见过的 stageId，和扫描线程的状态机无关，
    // 所以不用在每次写状态时同步一份（少一处能忘的地方）。
    snap.season = season_check();
    snap
}

/// **本局排期**（`Snapshot.rounds` 的拷贝）：结算落盘时用它，不用这一拍现读的那份。
///
/// 为什么：结算 / 退出那几拍出怪表常常已经拆了（和 `SceneGameData` 同一类问题），现读会缺回合；
/// 而 `Snapshot.rounds` 是 LoadingReadyUp 整局表定稿的（ADR-0208），才配进历史文件。
fn saved_schedule_now() -> BTreeMap<u32, Vec<LiveRound>> {
    with_state(|s| s.rounds.clone())
}

/// 本进程提权了吗（读游戏内存的前提；前端据此写提示）。
pub fn elevated() -> bool {
    #[cfg(target_os = "windows")]
    {
        crate::win::is_elevated()
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

// ---- 版本闸（ADR-0183）----
//
// 读取链是「类名 + 字段偏移」，偏移随客户端构建漂；`scripts/il2cpp_contract.json` 是拿某一版
// 客户端 pin 出来的，开发期拿它当闸门 —— 但**运行时**从来没人看一眼，
// 于是游戏一更新、偏移一漂，HUD 要么读不到、要么**读到错的东西照样画上屏**（后者更糟：
// 用户看不出来是错的）。
//
// 判据只用两个文件的大小，不读内容、更不碰游戏内存（硬边界不变）：
//   · `GameAssembly.dll`                                        ↔ `build.gameAssemblyBytes`
//   · `Arknights_Data\il2cpp_data\Metadata\global-metadata.dat` ↔ `build.metadataBytes`
// 这两个文件都是「构建产物」：内容一变长度几乎必变（本季实测 225,162,728 / 47,084,612）。

/// 契约里只取版本闸要用的三个字段。
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ContractBuild {
    client_version: String,
    metadata_bytes: u64,
    game_assembly_bytes: u64,
    /// 数据包对应哪一季（`act3autochess`）；老契约没有这两格，读出来是 `None`（= 不校验）
    #[serde(default)]
    act_id: Option<String>,
    /// 数据包的数据版本（`26-11-27-…`，上屏用）
    #[serde(default)]
    data_version: Option<String>,
}

#[derive(Deserialize)]
struct Contract {
    build: ContractBuild,
}

/// 编译期内嵌契约：exe 自带「这一版是对着哪一版客户端 pin 的」，装到别人机器上也不丢。
fn contract() -> Option<&'static ContractBuild> {
    static CACHED: OnceLock<Option<ContractBuild>> = OnceLock::new();
    CACHED
        .get_or_init(|| {
            serde_json::from_str::<Contract>(include_str!("../../scripts/il2cpp_contract.json"))
                .ok()
                .map(|c| c.build)
        })
        .as_ref()
}

/// 本机客户端与契约的比对结果（`self_check` 上报；`start()` 拿它决定要不要开扫）。
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildCheck {
    /// `ok` 指纹一致 / `mismatch` 明确不一致 / `no-game` 游戏没开 / `unknown` 指纹读不到
    pub state: &'static str,
    /// 契约那一版客户端（如 `2.8.01`）
    pub expected_version: String,
    pub expected_metadata_bytes: u64,
    pub expected_assembly_bytes: u64,
    /// 本机读到的两个文件大小（`None` = 没读到）
    pub actual_metadata_bytes: Option<u64>,
    pub actual_assembly_bytes: Option<u64>,
    /// 一句话说清结论（自检面板与 `app.log` 共用）
    pub detail: String,
}

/// 判定（纯函数）：两个指纹**都要对上**才算 `ok`；读不到就不判（`unknown`）。
fn judge_fingerprint(expected: (u64, u64), actual: (Option<u64>, Option<u64>)) -> &'static str {
    match actual {
        (Some(meta), Some(asm)) if meta == expected.0 && asm == expected.1 => "ok",
        (Some(_), Some(_)) => "mismatch",
        _ => "unknown",
    }
}

/// 目录里的文件有多大（不存在 / 读不到 = `None`）。
fn file_len(path: &std::path::Path) -> Option<u64> {
    std::fs::metadata(path).ok().map(|m| m.len())
}

/// 多个候选目录里挑一份指纹来判：**任一对上就算对上**；都对不上时挑第一份完整的（真换版了的那种），
/// 再否则第一份。同名进程不止一个时（本体 + 启动器）靠这条不误判。
fn pick_candidate(expected: (u64, u64), cands: &[(Option<u64>, Option<u64>)]) -> (Option<u64>, Option<u64>) {
    cands
        .iter()
        .find(|&&(m, a)| judge_fingerprint(expected, (m, a)) == "ok")
        .or_else(|| cands.iter().find(|&&(m, a)| m.is_some() && a.is_some()))
        .or_else(|| cands.first())
        .copied()
        .unwrap_or((None, None))
}

/// 比一次构建指纹（**只看文件大小**，不打开游戏进程读内存）。
pub fn build_check() -> BuildCheck {
    let Some(c) = contract() else {
        return BuildCheck {
            state: "unknown",
            expected_version: "?".into(),
            expected_metadata_bytes: 0,
            expected_assembly_bytes: 0,
            actual_metadata_bytes: None,
            actual_assembly_bytes: None,
            detail: "契约里没有构建指纹（scripts/il2cpp_contract.json）".into(),
        };
    };
    let base = BuildCheck {
        state: "unknown",
        expected_version: c.client_version.clone(),
        expected_metadata_bytes: c.metadata_bytes,
        expected_assembly_bytes: c.game_assembly_bytes,
        actual_metadata_bytes: None,
        actual_assembly_bytes: None,
        detail: String::new(),
    };
    let pids = w::find_pids(GAME_EXE);
    if pids.is_empty() {
        return BuildCheck { state: "no-game", detail: "游戏没开".into(), ..base };
    }
    // 同名进程可能不止一个（本体 + 启动器）：每个 pid 定位到目录、各算一份指纹，
    // **任一目录对上就算对上**；都对不上时拿第一份完整的报数（这种情况才是真的换版了）。
    let mut dirs: Vec<std::path::PathBuf> = Vec::new();
    for pid in pids {
        if let Some(dir) = w::exe_path(pid).and_then(|exe| exe.parent().map(|p| p.to_path_buf())) {
            if !dirs.iter().any(|d| d == &dir) {
                dirs.push(dir);
            }
        }
    }
    if dirs.is_empty() {
        return BuildCheck { detail: "读不到游戏 exe 路径".into(), ..base };
    }
    let expected = (c.metadata_bytes, c.game_assembly_bytes);
    let mut cands: Vec<(Option<u64>, Option<u64>)> = Vec::new();
    for dir in &dirs {
        // 客户端布局：IL2CPP 的元数据在 `_Data\il2cpp_data\Metadata`（国服 2.8.01 实测）；
        // 老一点的构建可能落在 `_Data\Managed\Metadata`，两个都试。
        let meta = [
            "Arknights_Data/il2cpp_data/Metadata/global-metadata.dat",
            "Arknights_Data/Managed/Metadata/global-metadata.dat",
        ]
        .iter()
        .find_map(|rel| file_len(&dir.join(rel)));
        cands.push((meta, file_len(&dir.join("GameAssembly.dll"))));
    }
    let pick = pick_candidate(expected, &cands);
    let (meta, asm) = pick;
    let state = judge_fingerprint(expected, (meta, asm));
    let detail = match state {
        "ok" => format!("Client {}（GameAssembly / metadata 两个指纹都一致）", c.client_version),
        "mismatch" => format!(
            "本版 HUD 对应 Client {}（GameAssembly {} / metadata {}），本机是 {} / {}；偏移可能已不成立，不开扫",
            c.client_version,
            c.game_assembly_bytes,
            c.metadata_bytes,
            asm.map(|v| v.to_string()).unwrap_or_else(|| "?".into()),
            meta.map(|v| v.to_string()).unwrap_or_else(|| "?".into()),
        ),
        _ => format!(
            "指纹读不到（GameAssembly {} / metadata {}）—— 未校验，按契约 {} 读",
            asm.map(|v| v.to_string()).unwrap_or_else(|| "?".into()),
            meta.map(|v| v.to_string()).unwrap_or_else(|| "?".into()),
            c.client_version
        ),
    };
    BuildCheck { state, actual_metadata_bytes: meta, actual_assembly_bytes: asm, detail, ..base }
}

// ---- 赛季闸（ADR-0187）----
//
// 版本闸（ADR-0183）只看两个 IL2CPP 产物的大小：**补丁只换活动数据 / 资源**时它会放行。
// 那种补丁恰恰是换季的常态 —— 偏移照旧能读、`300` 照旧能解，但 `autochess_bonds.json` 里
// 那 26 条的 `identifier → bondId` 已经重排了，于是层数 / 悬赏 / 策略全部挂到**别的名字**上，
// 而且界面上看不出来是错的。
//
// 判据只看**对局帧里的 `stageId`**（`act3autochess_m03` 的前缀）：`300` 是无条件读字符串的，
// 天然跨赛季；`802` 走 `act_of_stage_id` 的形状判据。**不拿 `PlayerData → autochessPerm.seasons`
// 的键来判** —— 那份字典同时留着老赛季的记录，用它当「当前赛季」从第一天起就会误报。

/// 本会话从对局帧里看到的赛季 id（`act3autochess` 这种，按字典序）。
static SEEN_ACTS: OnceLock<Mutex<std::collections::BTreeSet<String>>> = OnceLock::new();

fn seen_acts() -> &'static Mutex<std::collections::BTreeSet<String>> {
    SEEN_ACTS.get_or_init(|| Mutex::new(std::collections::BTreeSet::new()))
}

/// 赛季口径的比对结果（`self_check` 与实况快照共用）。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SeasonCheck {
    /// `ok` 与数据包同季 / `mismatch` 明确不同季 / `unknown` 还没看到本赛季的对局（不判）
    pub state: &'static str,
    /// 契约里那一季（数据包）的 id，如 `act3autochess`
    pub expected_act: String,
    /// 契约里的数据版本（上屏用）
    pub data_version: String,
    /// 本会话对局帧里看到的赛季 id（升序，通常只有一个）
    pub observed_acts: Vec<String>,
    /// 一句话说清结论（自检面板与 `app.log` 共用）
    pub detail: String,
}

/// 判定（纯函数）：**没有对局帧就不下结论**，只有看到别的赛季才算不一致。
///
/// 反过来判（「没看到 expected」就报错）会把「还没开局」当成换季，每次启动都假报一条；
/// 这份闸的用处是拦错数据，不是催用户去打一局。
fn judge_season(expected: &str, observed: &[String]) -> &'static str {
    if expected.is_empty() || observed.is_empty() {
        return "unknown";
    }
    if observed.iter().all(|act| act == expected) {
        "ok"
    } else {
        "mismatch"
    }
}

/// 记一次「这一局是哪个赛季」：抓包解出的 `stageId` 喂进来（`netsniff::save_scene`）。
///
/// 每个赛季只写一行日志（一局 `300` 只来一次，但 `802` 每局都来，别刷屏）。
pub fn note_scene_act(stage_id: &str) {
    let Some(act) = crate::netsniff::act_of_stage_id(stage_id) else { return };
    let fresh = seen_acts()
        .lock()
        .map(|mut s| s.insert(act.clone()))
        .unwrap_or(false);
    if !fresh {
        return;
    }
    let check = season_check();
    let expected = if check.expected_act.is_empty() { "?" } else { check.expected_act.as_str() };
    let data = if check.data_version.is_empty() { "?" } else { check.data_version.as_str() };
    crate::log_boot(&format!(
        "[season] 对局赛季 {act}，数据包 {expected}（{data}）：{}",
        check.detail
    ));
}

/// 比一次「数据包是哪一季 / 这一局是哪一季」。
pub fn season_check() -> SeasonCheck {
    let c = contract();
    let expected_act = c.and_then(|b| b.act_id.clone()).unwrap_or_default();
    let data_version = c.and_then(|b| b.data_version.clone()).unwrap_or_default();
    let observed_acts: Vec<String> = seen_acts()
        .lock()
        .map(|s| s.iter().cloned().collect())
        .unwrap_or_default();
    season_check_of(&expected_act, &data_version, &observed_acts)
}

/// 判定的对外形状（纯函数：契约那两格 + 见过的赛季 → 一次结果，单测直接喂）。
fn season_check_of(expected_act: &str, data_version: &str, observed_acts: &[String]) -> SeasonCheck {
    let state = judge_season(expected_act, observed_acts);
    let detail = match state {
        "ok" => format!("对局赛季 {expected_act}（与数据包一致）"),
        "mismatch" => format!(
            "数据包对应 {expected_act}（数据 {data_version}），这一局是 {}；\
             跨赛季会重排的表（盟约 / 策略 / 机变 / 悬赏）只写 id",
            observed_acts.join(" / ")
        ),
        _ if expected_act.is_empty() => "契约里没有赛季 id（未校验）".into(),
        _ => format!("还没看到本赛季的对局帧（未校验；数据包 {expected_act}）"),
    };
    SeasonCheck {
        state,
        expected_act: expected_act.to_string(),
        data_version: data_version.to_string(),
        observed_acts: observed_acts.to_vec(),
        detail,
    }
}

/// 开一次识别。
///
/// **幂等**：连着调多次不会起多个线程；每次调用都把 epoch +1，于是**上一个线程会安静退出**
/// （不碰状态），新线程接手 —— 这条是 2026-11-23 修「收起 HUD 再打开之后数据永远不更新」
/// 的关键（旧版用布尔 `RUNNING`，会留下「一个线程都不剩」的空档）。
///
/// 2026-11-27（ADR-0060，用户：「将启动内存扫描的按钮去了 …… 抓到新对局的 300 包后，自动开启
/// 内存扫描，对局结束后，自动关闭」）：**按钮已去掉**，调用点只剩 `netsniff::spawn_auto`
/// 那条编排线程（抓到本局 `300` → 这里；对局结束 → `stop()`）。HUD 打开 / 收起仍然不碰它。
///
/// `force = true`：**丢掉缓存、强制重扫**。默认 `false` 走快路 —— 上次扫到的对象如果还活着，
/// 只核一遍类指针就直接点读，一次 5 GB 的扫堆都不做。
pub fn start(app: tauri::AppHandle, force: bool) {
    // 版本闸（ADR-0183）：指纹**明确不一致**时不读内存 —— 读到错的排期 / 阶段画到看板上，
    // 比读不到更糟（用户看不出那是错的）。`no-game` / `unknown` 放行：前者本来就没得读，
    // 后者是「指纹读不到」（布局未知，不能凭猜拦人），自检里会写「未校验」。
    let build = build_check();
    if build.state == "mismatch" {
        let my_epoch = EPOCH.fetch_add(1, Ordering::SeqCst) + 1;
        crate::log_line(&app, &format!("[build] 拒绝开扫（epoch={my_epoch}）：{}", build.detail));
        with_state(|s| {
            // 新一局已经开打了，但这一版读不了：把上一局的内存侧状态清掉，
            // 别让看板顶着上一局的排期 / 阶段 / 首领（与 `force` 那条路同一个理由，ADR-0072）。
            *s = crate::snapshot::build_blocked(
                std::mem::take(s),
                elevated(),
                build.detail.clone(),
            );
        });
        publish(&app);
        return;
    }
    // 每次都 +1：旧线程看到自己的 epoch 过期就会退出
    let my_epoch = EPOCH.fetch_add(1, Ordering::SeqCst) + 1;
    // **抓包漏怪事件的「本局下界」**：`leaks.jsonl` 是跨局追加的，上一局的 `337` 不能算进这一局。
    // 采集端写完立刻落盘，所以「现在」足够；给 3 s 余量防「事件先到、start 后到」。
    LEAK_CUTOFF_MS.store(now_ms().saturating_sub(3_000), Ordering::SeqCst);
    seen_leaks().lock().unwrap_or_else(|e| e.into_inner()).clear();
    if force {
        // 用一个「不可能匹配」的 epoch 让缓存失效：线程读完发现不匹配就会重扫
        FORCE_SCAN.store(true, Ordering::SeqCst);
        // 强制重扫 = 用户明确要重读，把「这一局已收工」的标记清掉
        DONE_SEED.store(0, Ordering::SeqCst);
        // **换局水位线**（ADR-0072）：本局开赛时刻 = 采集端写 `scene.json` 的时刻。
        // 用文件时间而不是「上一次 start 的 seed」：HUD 重启 / 中途接管时也能算对，
        // 且「启动时正停在结算屏」不会被自己挡掉（水位线就是那一局的起点）。
        if let Some(at) = crate::netsniff::scene_at() {
            if at > 0 {
                MATCH_START_AT.store(at as i64, Ordering::SeqCst);
            }
        }
    }
    let el = elevated();
    if force {
        // `force = true` 的两个调用点都是「抓到新一局的 300」（`netsniff::spawn_auto`），
        // 于是这里就是**换局的时刻**：上一局的整份对局运行时必须作废（ADR-0072 / ADR-0213）。
        with_state(|s| {
            *s = crate::snapshot::new_match(std::mem::take(s), el);
        });
    } else {
        with_state(|s| {
            s.running = true;
            s.elevated = el;
            s.error = None;
            s.note = None;
            if s.phase.is_empty() {
                s.phase = "idle".into();
            }
        });
    }
    publish(&app);
    // 结算称号的类指针先热一次（ADR-0192）：结算那一刻再扫整堆太慢
    spawn_title_class_warmup();
    std::thread::spawn(move || {
        // **线程死掉必须留痕**（2026-12-09 07:08 那局：worker 一进去就没了，日志里一行都没有，
        // 界面上「所有内存相关功能静默失效」，只能靠猜）。这里兜住 panic：写一行 `[worker]`，
        // 并把错误交给前端显示。
        crate::log_line(&app, &format!("[worker] 启动（epoch={my_epoch}）"));
        let outcome = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            worker(&app, my_epoch)
        })) {
            Ok(v) => v,
            Err(payload) => {
                let msg = panic_text(payload.as_ref());
                crate::log_line(&app, &format!("[worker] 线程 panic：{msg}"));
                Err(format!("扫描线程崩了：{msg}（日志里有 [worker] 行）"))
            }
        };
        crate::log_line(&app, &format!(
            "[worker] 退出（epoch={my_epoch}，result={}）",
            match &outcome { Ok(_) => "ok".to_string(), Err(e) => format!("err: {e}") }
        ));
        if !alive(my_epoch) {
            return; // 已经被新的 start / stop 接管：状态归它管，别乱写
        }
        // 本局结算 + 记录落盘 / 中途退出 / 扫到已落盘局 → 线程自己收工（ADR-0052）：
        // worker 带回一个明确的结束类型，状态转换只在这里做一次（ADR-0213）。
        with_state(|s| {
            match outcome {
                Ok(WorkerEnd::Done(kind)) => {
                    *s = finish_worker(std::mem::take(s), kind);
                }
                Ok(WorkerEnd::Stopped) => {
                    s.running = false;
                    if s.phase != "live" {
                        s.phase = "idle".into();
                    }
                }
                Err(e) => {
                    s.running = false;
                    s.phase = "error".into();
                    s.error = Some(e);
                    s.note = None;
                }
            }
        });
        publish(&app);
    });
}

/// 停掉识别（对局结束后由 `netsniff::spawn_auto` 调；退出前也调）。**保留上一份排期**：
/// 下一局开扫时先看着旧表。
///
/// 只把 epoch +1 —— 在跑的线程会在 100 ms 内发现自己过期、安静退出（连扫堆中途也会在
/// 下一个检查点退出），所以「停止」永远是**立刻**生效，不会拖着一个 8 s 的扫描。
pub fn stop() {
    EPOCH.fetch_add(1, Ordering::SeqCst);
    with_state(|s| {
        *s = crate::snapshot::stopped(std::mem::take(s));
    });
}

fn publish(app: &tauri::AppHandle) {
    use tauri::Emitter;
    let snap = snapshot_now();
    let _ = app.emit("rounds-update", snap);
}

/// 手动推一次（`enemy_stats_stop` 这种不走 worker 的写状态后要用）。
pub fn publish_now(app: &tauri::AppHandle) {
    publish(app);
}

// ---------------------------------------------------------------------------
// 后台线程
//
// 生命周期用 **epoch 计数**而不是布尔：`start` / `stop` 每次都 +1，在跑的线程发现自己的
// epoch 过期就**安静退出**（不碰状态）。2026-11-23 用 `RUNNING` 布尔时踩到两个坑：
//   ① `stop()` 之后紧接着 `start()`（收起 HUD 又马上打开）会看到 `RUNNING == true`，
//      于是 `start` 直接返回、旧线程随后退出 —— 结果**一个线程都不剩**，数据永远不再更新；
//   ② 旧线程在 8 s 的扫堆里听不到 `STOP`，扫完才退出，而新 `start` 把 `STOP` 清成了 false，
//      于是它继续拿着**上一局的对象地址**点读 —— 看起来就是「数据不更新」。
// ---------------------------------------------------------------------------

#[cfg(target_os = "windows")]
enum Poll {
    /// 线程被 `start` / `stop` 接管了，安静退出
    Stopped,
    /// **自己收工**：本局结算 + 对局记录已落盘（ADR-0052），不用谁来接管
    Done,
    /// 该重新扫堆了（对象没了 / 换局 / 兜底超时）
    Rescan,
}

/// 后台线程的结束方式（ADR-0213）：外层据此只做一次 `Snapshot` 转换。
enum WorkerEnd {
    /// 被 `start` / `stop` 接管：外层按 epoch 丢弃，不写状态。
    Stopped,
    /// 自己收工：本局已经结束，由外层发一次 `snapshot::finished`。
    Done(DoneKind),
}

/// 本局怎么收工的。
enum DoneKind {
    /// 正常结算，对局记录已落盘；备注用 `session.saved`。
    Settled,
    /// 采集端确认中途退出，已按「未结算」落盘。
    Abandoned,
    /// 扫到的那份对象属于已经结算落盘的上一局，不再采用。
    AlreadySaved { scanned_ms: u64 },
}

/// 把 worker 的结束类型翻成唯一一次收尾转换（ADR-0213）。
///
/// 备注是界面文案，留在这里；快照字段策略在 `snapshot::finished`。
fn finish_worker(s: Snapshot, kind: DoneKind) -> Snapshot {
    let saved_path = s.session.as_ref().and_then(|x| x.saved.clone());
    let (note, scanned_ms) = match kind {
        DoneKind::Settled => (
            match saved_path {
                Some(p) => format!(
                    "本局已结算：对局记录已保存（{p}），内存扫描自动停止、对局状态已清空。下一局抓到 300 会自动开扫"
                ),
                None => "本局已结算：内存扫描自动停止、对局状态已清空。下一局抓到 300 会自动开扫".into(),
            },
            None,
        ),
        DoneKind::Abandoned => (
            "这一局中途退出（没有走到结算），记录已按「未结算」保存".into(),
            None,
        ),
        DoneKind::AlreadySaved { scanned_ms } => (
            "这一局已经结算并落盘了（内存里还留着对象，但不再采用）。点「启动」开始下一局".into(),
            Some(scanned_ms),
        ),
    };
    crate::snapshot::finished(s, note, scanned_ms)
}

/// 一次扫堆拿到的东西：下次 HUD 打开时先用它**校验**一遍，还在就直接点读，不再扫 5 GB。
#[cfg(target_os = "windows")]
#[derive(Clone)]
struct Cache {
    pid: u32,
    status_addr: Option<usize>,
    /// `AutoChessBattleSceneStatus` 的类指针（同上）
    status_class: u64,
    /// 持有 status 的协议对象（302/300；ADR-0152）：status = `[proto+0x18]`（300 走 `+0x18+0x48`）
    proto_addr: Option<usize>,
    proto_class: u64,
    proto_is_allstate: bool,
    /// `SceneGameData`（准备阶段也有；ADR-0045）
    scene_addr: Option<usize>,
    scene_class: u64,
    /// 客户端 `RunTimeScenePlayerData` ×4（布阵 / 盟约 / 金币；ADR-0047）
    runtime_players: Vec<(usize, u64)>,
    /// 位玩家的布阵字典（形状扫认不出对象时改走它）
    runtime_dict: Option<usize>,
    runtime_dict_class: u64,
    /// 客户端 `StaticScenePlayerData` ×4（昵称 / 策略）
    static_players: Vec<(usize, u64)>,
    /// `AutoChessBattleSceneData`（ADR-0054 的指针链根；有它就不用再扫堆）
    sd: Option<usize>,
    sd_class: u64,
    /// **本局信息**（`AutoChessDataCenter`，ADR-0055）：确认本局信息 / 选策略阶段就已经有
    /// 首领 / 隐藏首领 / 禁用盟约 / modeId / seed —— 进对局之前 `SceneGameData` 还不存在，
    /// 这是那段窗口里唯一能读到「本局是哪一局」的地方。
    center_addr: Option<usize>,
    center_class: u64,
    /// 客户端 `SelfBattleRoundStatus`（自战应出 / 已杀 / 已漏；ADR-0048）
    self_addr: Option<usize>,
    self_class: u64,
    // 布阵字典（上面那对 `runtime_dict` / `runtime_dict_class` 就是它）
    /// 下次重扫**先扫这些区段**（上次对象待过的地方，通常几十 MB 而不是 5 GB）
    hint: Vec<(usize, usize)>,
    /// `enemy_` 字符串对象集合：**跨局不变**（全局资源），缓存下来连第一遍都不用扫
    strings: std::sync::Arc<std::collections::HashSet<u64>>,
}

/// 缓存：上次扫堆拿到的对象地址。**放全局**，因为它要活过 `stop()` ——
/// 放在 worker 的局部变量里等于「HUD 一收起就丢」，重开又得扫 5 GB（2026-11-23 实测 7.7 s）。
static CACHE: OnceLock<Mutex<Option<Cache>>> = OnceLock::new();

/// **上一次为什么要重扫**（诊断用）：缓存失效 / 对象头变了 / 空表超时 …… 写一句话进 `note`，
/// HUD 上就能直接看到 —— 2026-11-24 排查「准备阶段读不到」时全靠行为反推，太慢。
static LAST_WHY: OnceLock<Mutex<String>> = OnceLock::new();

#[cfg(target_os = "windows")]
fn why(msg: &str) {
    if let Ok(mut g) = LAST_WHY.get_or_init(|| Mutex::new(String::new())).lock() {
        *g = msg.to_string();
    }
}

#[cfg(target_os = "windows")]
fn last_why() -> String {
    LAST_WHY
        .get_or_init(|| Mutex::new(String::new()))
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

#[cfg(target_os = "windows")]
fn cache_get() -> Option<Cache> {
    CACHE.get_or_init(|| Mutex::new(None)).lock().unwrap().clone()
}

#[cfg(target_os = "windows")]
fn cache_put(c: Option<Cache>) {
    *CACHE.get_or_init(|| Mutex::new(None)).lock().unwrap() = c;
}

/// 缓存哪儿不对了；`None` = 还能用。
///
/// 返回**原因**（而不是只返回 bool）是 2026-11-29 加的：R8 冻住那一次，`app.log` 里只有
/// 几条「扫描：……」然后一片沉默 —— 分不清是「对象没了」「提示区段扫到旧对象」还是「状态过期」。
/// 现在 worker 把这句写进日志，下次再冻就能直接知道是哪一条挂了。
///
/// 判据分两档：
///   · **必要对象**（场景 / 状态 / 根对象 / 本局信息）没了 → 返回原因，worker 重扫；
///   · **可选对象**（记录板玩家 / 自战 / 布阵字典）没了 → 就地把它从缓存里摘掉，**不重扫**。
///     它们本来就是按类名挑的、重扫也未必挑得回来，以前一死就整份缓存作废 —— 那就是
///     「扫 → 拒 → 扫」空转（也顺手把 2026-11-29 R8 那条路堵死：那一天日志里 29 分钟没有读数）。
#[cfg(target_os = "windows")]
fn cache_invalid(h: w::Handle, c: &mut Cache) -> Option<&'static str> {
    if c.scene_addr.is_none()
        && c.status_addr.is_none()
        && c.sd.is_none()
        && c.center_addr.is_none()
    {
        return Some("缓存里没有本局对象（上一局的空壳）");
    }
    // 场景数据（准备阶段只有它）：类指针不对 = 换局 / 对局结束，重扫
    if let Some(a) = c.scene_addr {
        if c.scene_class == 0 || w::rd_u64(h, a) != Some(c.scene_class) {
            return Some("场景对象没了");
        }
    }
    // 服务静态单例链（ADR-0247）：缓存里没有状态对象时先补一份（O(1) 点读）。
    // 注意不要无条件覆盖还活着的缓存地址 —— 同一回合多份状态对象谁带盟约载荷是 ADR-0074 / ADR-0138 的选型结果。
    if c.status_addr.is_none() {
        if let Some((sv, cls)) = status_from_service_chain(h) {
            c.status_addr = Some(sv);
            c.status_class = cls;
        }
    }
    if let Some(mut a) = c.status_addr {
        if c.status_class == 0 || w::rd_u64(h, a) != Some(c.status_class) {
            // 状态地址失效：服务静态链优先（ADR-0247），其次协议锚点（ADR-0152，协议对象还在
            // 就直接 `[proto+off]` 换一份）—— 都拿不到才重扫。
            let fixed = status_from_service_chain(h).or_else(|| {
                c.proto_addr
                    .and_then(|p| status_from_proto(h, p, c.proto_class, c.proto_is_allstate))
            });
            if let Some((sv, cls)) = fixed {
                a = sv;
                c.status_addr = Some(sv);
                c.status_class = cls;
            } else {
                return Some("战场状态对象没了");
            }
        }
        // 类对了**还不够**：每局都会留下上一局的状态对象（它一直活着、类指针也对），
        // 所以再看一眼「阶段截止时刻」—— 一个还活着的阶段，截止时刻不会停在 5 分钟以前。
        // 这条把「HUD 关了很久、中途换了局」挡在缓存外面，直接重扫。
        //
        // 但**结算 / 结束 / 暂停**要放过：那几拍本来就停在最后一刻，`force_end` 过了 5 分钟
        // 是正常的。以前一刀切，结果结算屏挂 5 分钟以上就进入「拒 → 重扫 → 还是它 → 再拒」，
        // 看板冻在最后一回合（2026-11-29 那局收尾时也走了一遍这条）。
        if let Some(st) = read_status(h, a) {
            // 上一局结算留下的对象：它「不旧」，但不是这一局的（ADR-0072）
            let before = status_before_match(
                st.state,
                st.force_end,
                now_secs(),
                MATCH_START_AT.load(Ordering::SeqCst),
            );
            let stale = !matches!(st.state, 7 | 8 | 9)
                && st.force_end > 0
                && now_secs() - st.force_end > STATUS_STALE_SECS;
            if before || stale {
                // 先试服务静态链（ADR-0247）：链自带新鲜度闸门，换到当前那一份就不算失效。
                if let Some((sv, cls)) = status_from_service_chain(h) {
                    c.status_addr = Some(sv);
                    c.status_class = cls;
                } else if before {
                    return Some("状态对象是上一局的（阶段截止时刻早于本局开赛）");
                } else {
                    return Some("状态对象是旧的（阶段截止时刻停在 5 分钟以前）");
                }
            }
        }
    }
    // ---- 以下是**可选**对象：死了就摘掉，别拖累整份缓存 ----
    // 布阵字典（ADR-0047）
    if let Some(d) = c.runtime_dict {
        if c.runtime_dict_class == 0 || w::rd_u64(h, d) != Some(c.runtime_dict_class) {
            c.runtime_dict = None;
            c.runtime_dict_class = 0;
        }
    }
    // 自战回合状态（ADR-0048）
    if let Some(a) = c.self_addr {
        if c.self_class == 0 || w::rd_u64(h, a) != Some(c.self_class) {
            c.self_addr = None;
            c.self_class = 0;
        }
    }
    // 记录板的玩家对象（ADR-0047）：逐份核，死一份摘一份（换局时这四份是新对象，
    // 上一局的还活着、类也对，所以只认「类都对不上」的那些）。
    c.runtime_players
        .retain(|&(a, cls)| cls != 0 && w::rd_u64(h, a) == Some(cls));
    c.static_players
        .retain(|&(a, cls)| cls != 0 && w::rd_u64(h, a) == Some(cls));
    None
}

/// 这个状态对象是不是「旧的」：还在打（不是结算 / 结束 / 暂停），而阶段截止时刻已经过了 5 分钟。
///
/// 用它把「扫到的旧状态」挡在缓存外面。**必须和 `cache_invalid` 用同一条判据**：
/// 只在一头挡，另一头还会把它塞回来 —— 那就是「扫完 → 拒 → 拿同一份提示再扫」的死循环
/// （2026-11-29 08:03 实机：R8 之后 29 分钟一次「读数」都没有）。
#[cfg(target_os = "windows")]
fn status_is_stale(h: w::Handle, va: usize) -> bool {
    match read_status(h, va) {
        Some(st) => stale_status_at(st.state, st.force_end, now_secs()),
        None => false,
    }
}

/// `status_is_stale` 的纯函数版：`state` / `force_end` / `now` 三个数就能判（单测直接对拍）。
///
/// 7 `SETTLE` / 8 `END` / 9 `PAUSE` 一律不算旧：那几拍本来就不再有下一拍，
/// 结算屏挂一小时也是同一个 `force_end`（以前一刀切，挂 5 分钟以上就自锁）。
#[cfg(any(target_os = "windows", test))]
fn stale_status_at(state: i32, force_end: i64, now: i64) -> bool {
    !matches!(state, 7 | 8 | 9) && force_end > 0 && now - force_end > STATUS_STALE_SECS
}

/// 这个状态对象是不是**上一局的**。
///
/// 两条判据（`docs/adr/0072`）：
///   ① 有 `force_end`：早于本局开赛（留 `MATCH_START_GRACE_SECS` 余量）= 上一局的；
///   ② 没有 `force_end`（结算那几拍可能不写）：新局头 `NEW_MATCH_SETTLE_GUARD_SECS` 内不可能是
///      结算 / 结束 —— 那两份状态只可能来自上一局。
///
/// 和 `stale_status_at` 分开：那条判「放太久」，这条判「不是这一局」—— 结算对象放到下一局
/// 开打依然「不旧」（`state=7` 被豁免），但它一定不属于这一局。
#[cfg(any(target_os = "windows", test))]
fn status_before_match(state: i32, force_end: i64, now: i64, match_start: i64) -> bool {
    if match_start <= 0 {
        return false;
    }
    if force_end > 0 {
        return force_end + MATCH_START_GRACE_SECS < match_start;
    }
    matches!(state, 7 | 8) && now - match_start < NEW_MATCH_SETTLE_GUARD_SECS
}

#[cfg(target_os = "windows")]
fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// 把 `catch_unwind` 抓到的东西转成一句话（`&str` / `String` / 其他）。
#[cfg(target_os = "windows")]
fn panic_text(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "（没有文案的 panic）".into())
}

/// 毫秒时间戳（敌人四维那次采样的时刻，前端写「N 秒前」用）。
#[cfg(target_os = "windows")]
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// 没找到东西时的重试间隔：15 s → 30 s → 60 s（封顶）。扫一次要 8 s、读 5 GB，
/// 不能像第一版那样「扫不到就每 10 s 再来一遍」—— 那等于一直在读游戏内存。
fn backoff_ms(fails: u32) -> u64 {
    match fails {
        // 第一次失败只等 8 s：多半是「人已经在对局外点了启动，对局马上要开」——
        // 等 15 s 才开始第二次扫，进对局后要空好一会儿（2026-11-24 用户反馈「更新不及时」）。
        0 => 8_000,
        1 => 15_000,
        2 => 30_000,
        _ => 60_000,
    }
}

#[cfg(target_os = "windows")]
fn wait_ms(ms: u64, my_epoch: u64) -> bool {
    let step = Duration::from_millis(100);
    let mut left = Duration::from_millis(ms);
    while left > Duration::ZERO {
        if !alive(my_epoch) {
            return true;
        }
        let s = step.min(left);
        std::thread::sleep(s);
        left -= s;
    }
    !alive(my_epoch)
}

#[cfg(target_os = "windows")]
fn worker(app: &tauri::AppHandle, my_epoch: u64) -> Result<WorkerEnd, String> {
    use w::{find_pid, open};

    // 缓存从**全局**拿：HUD 收起只是让线程退出，对象地址留着给下次打开用
    let mut cached: Option<Cache> = cache_get();
    let mut fails: u32 = 0;
    // 缓存失效的次数（换局 / 对象被回收）：用来给「失效 → 重扫」之间加退让，
    // 否则不在对局时（大厅 / 结算后）会变成「扫 6.4 s → 失效 → 立刻再扫」的死循环。
    let mut invalidations: u32 = 0;
    // **连续**几次「刚扫完就失效」（`invalid_streak`）：用来判「区段提示已经不可信」。
    // 和 `invalidations` 不同 —— 那个只看 30 s 内的总量、用来定退让间隔；这个只看连续次数，
    // 连 3 次就丢掉提示强制全量（见快路里那段注释）。
    let mut invalid_streak: u32 = 0;
    let mut last_invalid: Option<std::time::Instant> = None;
    // 上一次的「区域提示」/ 字符串集合：`Poll::Rescan` 与缓存失效都把它接过来
    // （否则每次重扫都是全量 5 GB —— 2026-11-24 实测 8 s，用户看到的「更新不及时」就是它）。
    let mut reuse_hint: Vec<(usize, usize)> = Vec::new();
    let mut reuse_strings: Option<std::sync::Arc<std::collections::HashSet<u64>>> = None;
    // 上一次缓存的行数（只给「提示区段扫得够不够」当参照）
    // 上一次「扫描命中组合」的签名（诊断日志去重）
    let mut last_scan_sig = String::new();
    // 上一次跑到「全量」那一档是什么时候（ADR-0137：全量扫按时间闸，不再按计数闸）
    let mut last_full_scan: Option<Instant> = None;
    // **重扫也不能丢的两样**（ADR-0137）：
    //   `reuse_anchor`：本局对象的一个类指针（圈元数据邻域用；猜错就整局扫不到状态对象）
    //   `reuse_sd`：对局根对象的地址 + 类指针（`find_battle_scene` 要全堆找两遍，约 7 s）
    // 两者都只在「对象头 / 类名还对得上」时才用，对不上就回到老的找法。
    let mut reuse_anchor: u64 = 0;
    let mut reuse_sd: Option<(usize, u64)> = None;
    //   `reuse_proto`：上一拍认到的协议对象（302/300）。status 直接 `[proto+off]`（ADR-0152）；
    //   提示档没扫到它时也靠它把状态接回来，不用等下一次全量。
    let mut reuse_proto: Option<(usize, u64, bool)> = None;
    //   `reuse_center`：本局信息对象（`AutoChessDataCenter`，ADR-0055）。它一丢，
    //   `scan_scope` 会落到 `find_center_by_class` —— 那是又一次**全堆实例搜索**（约 2 s）。
    let mut reuse_center: Option<(usize, u64)> = None;
    // 连着几趟「全量 + 零命中」（ADR-0137）：两次就说明手上的字符串集合过期了，下一趟重收
    let mut empty_full_scans: u32 = 0;
    // **当前正在读的这一局的 `stageSeed`**（0 = 还没采用任何一局）。
    // 用来区分「我们这一局刚结束」与「扫到的是更早那局的遗留」—— 后者绝不能关掉扫描
    // （用户 2026-11-26：「自动关扫描功能经常读到旧数据，导致错误关闭」）。
    let mut last_seed: i32 = 0;
    // 已经拿到过本局身份吗（大厅里没有）；以及「对象刚重建」连试了几次 —— 决定能不能不清屏地等
    let mut had_identity = false;
    let mut identity_misses: u32 = 0;
    // 「服务端状态对象一直没扫到」那条重扫连试了几次（ADR-0133；2026-12-08 实机 R5~R9 连续 12 分钟）。
    // 为什么单独计数：那种重扫**每次都扫得到场景 / 排期**，`identity_misses` 会被归零，
    // 于是 `allow_full` 永远是假；status 一旦被搬到提示窗口（+24 MB）之外就再也找不回来。
    // 这里每 5 次这种重扫强制一次全量，把它捞回来。
    let mut no_status_misses: u32 = 0;
    // 这一局里**见过场景对象 / 根对象**（强身份）。它消失之后如果只扫到状态对象，
    // 就该怀疑「提示区段过期、扫到的是旧状态」（见下面 `weak_scans`）。
    let mut had_strong = false;
    // 连续几次「只扫到状态对象」—— 连续 3 次就认了（R15 首领战场景对象本来就会没）
    let mut weak_scans: u32 = 0;

    loop {
        if !alive(my_epoch) {
            return Ok(WorkerEnd::Stopped);
        }
        // ⓪ 采集端说这局结束了、心跳也停了 → 中途退出：先把记录落盘再收工
        //    （正常结算走 `poll` 里那条 `state=7`，这里只兜「没走到结算」的局）
        if finalize_abandoned(app) {
            // 状态由线程外层统一落一次（ADR-0213），这里只报「怎么结束的」。
            return Ok(WorkerEnd::Done(DoneKind::Abandoned));
        }
        let Some(pid) = find_pid(GAME_EXE) else {
            cached = None;
            cache_put(None);
            with_state(|s| {
                *s = crate::snapshot::no_process(
                    std::mem::take(s),
                    "没找到 Arknights.exe（游戏没开？开起来这一行会自己变）".into(),
                );
            });
            publish(app);
            if wait_ms(3_000, my_epoch) {
                return Ok(WorkerEnd::Stopped);
            }
            continue;
        };

        let Some(proc) = open(pid) else {
            // 读不了 = 被拒（反作弊挡了 / 游戏进程被保护）。这是**不可重试**的：再扫一万次也一样。
            // 提权不是这里的事：清单是 requireAdministrator、启动闸在 main.rs（ADR-0182），
            // 能跑到这一拍的进程一定是管理员的。
            return Err(format!(
                "读不了游戏进程 pid={pid}（OpenProcess 被拒：游戏进程受保护，或提权状态异常）"
            ));
        };

        // 进程换了（游戏重启）→ 缓存里全是旧地址，直接作废
        if cached.as_ref().map(|c| c.pid) != Some(pid) {
            cached = None;
            cache_put(None); // 游戏重启过：类指针全变了
            reuse_proto = None;
        }
        // 类指针跨 HUD 重启缓存（ADR-0152；ADR-0247 加了服务类）：每个游戏进程只读一次 `classes.txt`。
        // 换进程先把四个原子清零（旧指针一定无效），再按文件里验得过的恢复。
        if CLASS_CACHE_PID.load(Ordering::SeqCst) != pid {
            CLASS_CACHE_PID.store(pid, Ordering::SeqCst);
            STATUS_CLASS.store(0, Ordering::SeqCst);
            PROTO_CLASS.store(0, Ordering::SeqCst);
            ALLSTATE_CLASS.store(0, Ordering::SeqCst);
            SERVICE_CLASS.store(0, Ordering::SeqCst);
            *CLASS_CACHE_SAVED.lock().unwrap_or_else(|e| e.into_inner()) = None;
            let n = load_classes(proc.handle);
            crate::log_line(
                app,
                &format!("[proto] 类指针从缓存读回（{n}/4 个通过类名校验）"),
            );
        }
        // 相机探针已经不再依赖这里（ADR-0082：`spawn_camera_probe` 是独立线程），
        // 删掉这条调用，免得两处同时读、把「换档」日志打成两份。

        // `rounds_start(force = true)`：这一轮不许走快路（HUD 上那颗状态筹码点一下就是它）
        let force = FORCE_SCAN.swap(false, Ordering::SeqCst);
        if force {
            cached = None;
            cache_put(None);
        }

        // ---- 快路：缓存还活着就直接点读，**不扫堆** ----
        if let Some(mut c) = cached.clone() {
            let status_before = (c.status_addr, c.status_class);
            if let Some(reason) = cache_invalid(proc.handle, &mut c) {
                reuse_hint = c.hint.clone();
                reuse_strings = Some(c.strings.clone());
                // 根对象 / DataCenter 的地址先接过来（ADR-0137）：下一趟扫能省掉一次全堆找
                if let (Some(sd), cls) = (c.sd, c.sd_class) {
                    if cls != 0 {
                        reuse_sd = Some((sd, cls));
                    }
                }
                if let Some(p) = c.proto_addr {
                    reuse_proto = Some((p, c.proto_class, c.proto_is_allstate));
                }
                if let (Some(ca), cls) = (c.center_addr, c.center_class) {
                    if cls != 0 {
                        reuse_center = Some((ca, cls));
                    }
                }
                cached = None; // 对象没了（换局 / 退出对局）→ 落下去重扫
                why(&format!("缓存失效（{reason}）"));
                cache_put(None);
                // **刚扫完又失效**：连 3 次就说明手上这份「区段提示」不可信了（对象搬到了窗口外，
                // 提示里只剩旧的那份）。以前这里只做退让、不清提示 —— 而 `allow_full` 里的
                // `identity_misses` 只在「扫不到东西」那条分支里加，这条分支扫得到（扫到的是旧的），
                // 于是永远只扫旧区段：「扫 → 拒 → 扫」空转，一次读数都推不出去
                // （2026-11-29 08:03 实机：R8 之后 29 分钟没有一条「读数」，直到这一局结束）。
                // 现在连 3 次就丢掉提示、下一次强制全量（7~8 s，一次性）。
                invalid_streak = invalid_streak.saturating_add(1);
                if invalid_streak == 1 || invalid_streak % 3 == 0 {
                    crate::log_line(
                        &app,
                        &format!("缓存失效（第 {invalid_streak} 次）：{reason}"),
                    );
                }
                // 第二次还失效就把看板标成「扫描中」：以前这时候 `phase` 还停在 `live`，
                // 界面上看着一切正常、其实已经读不进去了（R8 冻住那次就是这样）。
                if invalid_streak == 2 {
                    with_state(|s| {
                        s.phase = "scanning".into();
                        s.note = Some("读到的对象已经过期，正在重扫（上一份数据先留着）".into());
                    });
                    publish(app);
                }
                if invalid_streak == 3 {
                    reuse_hint.clear();
                    crate::log_line(
                        &app,
                        &format!("缓存连续 {invalid_streak} 次失效 → 丢掉区段提示、强制全量重扫（{reason}）"),
                    );
                }
                // 但要**先退让一下**：不在对局时（大厅 / 结算后）缓存里的对象早就死了，
                // 直接重扫就是「扫 6.4 s → 失效 → 再扫」的死循环（2026-11-24 17:4x 实测 ~30% 单核）。
                // 30 s 内没有新的失效就重置，避免把正常换局也拖慢。
                if last_invalid.map(|t| t.elapsed().as_secs() > 30).unwrap_or(true) {
                    invalidations = 0;
                }
                invalidations = invalidations.saturating_add(1);
                last_invalid = Some(std::time::Instant::now());
                let pause = match invalidations {
                    1 => 500,
                    2 => 1_000,
                    _ => 5_000,
                };
                if wait_ms(pause, my_epoch) {
                    return Ok(WorkerEnd::Stopped);
                }
            } else {
                // 诊断（ADR-0247）：这一轮缓存里的状态地址是不是被静态链换了一份（对象重建 / 换回合）。
                if (c.status_addr, c.status_class) != status_before {
                    if let Some((sv, cls)) = status_from_service_chain(proc.handle) {
                        if c.status_addr == Some(sv) && c.status_class == cls {
                            crate::log_line(
                                &app,
                                &format!(
                                    "[status] 静态链换到 0x{sv:X}（旧 {}）",
                                    status_before
                                        .0
                                        .map(|v| format!("0x{v:X}"))
                                        .unwrap_or_else(|| "-".to_string())
                                ),
                            );
                        }
                    }
                }
                invalid_streak = 0;
                with_state(|s| {
                    s.pid = Some(pid);
                    s.phase = "live".into();
                    s.error = None;
                });
                // 把 poll 包一层：一拍拍出 panic 时线程会**静默死掉**（stderr 不在 app.log），
                // 界面就永远停在最后那一拍 —— 2026-12-06 23:41 那局很像。这里吞掉并留一行日志。
                let stepped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    poll(app, my_epoch, proc.handle, &mut c)
                }));
                let step = match stepped {
                    Ok(v) => v,
                    Err(payload) => {
                        let msg = panic_text(payload.as_ref());
                        crate::log_line(&app, &format!("[poll] panic：{msg}（已吞掉，继续重扫）"));
                        Poll::Rescan
                    }
                };
                match step {
                    Poll::Stopped => return Ok(WorkerEnd::Stopped),
                    Poll::Done => return Ok(WorkerEnd::Done(DoneKind::Settled)),
                    Poll::Rescan => {
                        // 重扫原因写一行：HUD 冻在某一回合时，这一行直接说是哪个判据挂了
                        crate::log_line(&app, &format!("重扫：{}", last_why()));
                        // **「服务端状态没了」先只找状态对象**（ADR-0137）：这一路以前直接走完整重扫，
                        // 把 15 回合的出怪表也重找一遍（那是贵的那部分）。状态对象本身是形状可搜的
                        // 单对象，在「提示 → 放宽 24 MB」里一两百毫秒就能找回来。
                        // 找回来就把地址接回缓存、直接继续点读 —— 一趟全量扫都不做。
                        let try_status_only = last_why().contains("没扫到服务端状态")
                            && c.status_addr.is_none()
                            && now_ms().saturating_sub(LAST_STATUS_ONLY_MS.load(Ordering::SeqCst))
                                >= 5_000;
                        if try_status_only {
                            LAST_STATUS_ONLY_MS.store(now_ms(), Ordering::SeqCst);
                            let anchor = [c.center_class, c.scene_class, c.sd_class, c.status_class]
                                .into_iter()
                                .find(|v| *v != 0)
                                .unwrap_or(0);
                            let t_s = Instant::now();
                            let all_regions = w::regions(proc.handle);
                            let chain_head =
                                c.sd.and_then(|sd| read_chain_head(proc.handle, sd));
                            let proto = c
                                .proto_addr
                                .map(|p| (p, c.proto_class, c.proto_is_allstate));
                            if let Some((va, cls)) = find_status_only(
                                proc.handle,
                                &c.hint,
                                &all_regions,
                                anchor,
                                chain_head,
                                proto,
                            ) {
                                c.status_addr = Some(va);
                                c.status_class = cls;
                                crate::log_line(
                                    &app,
                                    &format!(
                                        "[status] 只找状态对象命中 0x{va:X}（{} ms，没做全量重扫）",
                                        t_s.elapsed().as_millis()
                                    ),
                                );
                                cache_put(Some(c.clone()));
                                cached = Some(c);
                                continue;
                            }
                            crate::log_line(
                                &app,
                                &format!(
                                    "[status] 提示窗口里没有状态对象（{} ms）→ 退回完整重扫",
                                    t_s.elapsed().as_millis()
                                ),
                            );
                        }
                        // **重扫之前先把「还能读的那一份状态」推一次**。
                        //
                        // 2026-11-26 实机：R11 之后场景对象 / 对局根对象消失，只剩状态对象，
                        // 于是 poll 每拍都返回 Rescan → 一次 `读数` 都不发 → HUD 整段冻在 R11
                        // （用户：「现在停在了 11 回合」）。其实那一拍 `state` / `round` / 玩家
                        // 还读得出来 —— 换表那几十秒不该把整块看板冻住。
                        if let Some(a) = c.status_addr {
                            if w::rd_u64(proc.handle, a) == Some(c.status_class) {
                                if let Some(mut st) = read_status(proc.handle, a) {
                                    // 这一份是**临时**读出来的，`char_output` 是空的；补上「上一场」
                                    // 那份，否则每次重扫输出卡都会闪没（ADR-0123）。
                                    let seed = c
                                        .scene_addr
                                        .and_then(|sa| read_scene(proc.handle, sa))
                                        .map(|s| s.stage_seed)
                                        .unwrap_or(0);
                                    let g = LAST_CHAR_OUTPUT.lock().unwrap_or_else(|e| e.into_inner());
                                    if seed != 0 && g.0 == seed && !g.2.is_empty() {
                                        st.char_output = g.2.clone();
                                        st.char_output_round = g.1;
                                    }
                                    drop(g);
                                    crate::log_line(
                                        &app,
                                        &format!(
                                            "重扫期间仍能读状态：state={} round={}",
                                            st.state, st.round
                                        ),
                                    );
                                    with_state(|s| {
                                        s.status = Some(st);
                                        // 阶段文字跟着刷新，别让用户以为死了
                                        s.phase = "scanning".into();
                                    });
                                    publish(&app);
                                }
                            }
                        }
                        // 重扫不是「从零开始」：把这一轮的**区段提示 / 字符串集合**接过来用
                        // （见下面 `scan` 的注释 —— 不接的话每次对象重建都要全量扫一遍，
                        // 实测 8 s 一停，用户看到的「更新不及时」就是这个）
                        reuse_hint = c.hint.clone();
                        reuse_strings = Some(c.strings.clone());
                        if let (Some(sd), cls) = (c.sd, c.sd_class) {
                            if cls != 0 {
                                reuse_sd = Some((sd, cls));
                            }
                        }
                        if let Some(p) = c.proto_addr {
                            reuse_proto = Some((p, c.proto_class, c.proto_is_allstate));
                        }
                        if let (Some(ca), cls) = (c.center_addr, c.center_class) {
                            if cls != 0 {
                                reuse_center = Some((ca, cls));
                            }
                        }
                        // 「读到旧对象」这种重扫**不能复用区段提示** —— 提示里正是那个旧对象
                        // 所在的区段，复用就一定会再扫到它，白扫一轮（2026-11-28 实机）。
                        if last_why().contains("旧对象") {
                            reuse_hint = Vec::new();
                        }
                        cached = None;
                        cache_put(None);
                        continue;
                    }
                }
            }
        }

        // ---- 扫堆：先按「区域提示」只扫上次命中的那几个区段，不行再全量 ----
        // 提示 / 字符串来自**上一次那份缓存**（上面 `Poll::Rescan` 与失效分支接过来的）：
        // 同一局里对象重建（换阶段 / 表重建）时，新区段通常就在旧区段旁边，0.2 s 就能扫完；
        // 扫不到 `scan` 会自己退回全量，不会因为提示过期而永远停在空态。
        let hint = reuse_hint.clone();
        with_state(|s| {
            s.pid = Some(pid);
            s.phase = "scanning".into();
            s.note = Some(if hint.is_empty() {
                format!("正在扫游戏堆（约 1~2 s）。上次重扫原因：{}", {
                    let w = last_why();
                    if w.is_empty() { "（还没扫过）".to_string() } else { w }
                })
            } else {
                "正在重扫（先扫上次的区段，通常 0.2 s 内）".into()
            });
            s.error = None;
        });
        publish(app);

        let t0 = Instant::now();
        // 这一趟是「服务端状态一直没扫到」那条重扫吗？它和「对象刚重建」不一样：那种重扫
        // 每次都扫得到场景 / 排期，`identity_misses` 会被归零，所以 `allow_full` 永远为假，
        // status 一旦被搬出提示窗口就再也找不回来（2026-12-08 实机 R5~R9 连续 12 分钟）。
        // 「缓存失效（战场状态对象没了）」也按这条走：旧对象已经死了，新对象多半不在提示窗口里，
        // 提示档没有状态就不该算命中，否则要多空转一个 10 s 周期才轮到全量（ADR-0150）。
        let no_status_scan = last_why().contains("没扫到服务端状态")
            || last_why().contains("战场状态对象没了");
        // 允许全量扫吗（ADR-0137 改成**时间闸**，不再是「每 8 次 / 每 5 次」的计数闸）：
        //   · 还没拿到过本局身份（大厅 / 选策略 / 刚开局）→ 直接全量；
        //   · 没有提示可扫 → 只能全量；
        //   · 其余情况：距上一次全量超过 `FULL_SCAN_GAP_MS` 才允许再全量。
        //
        // 为什么换成时间闸：以前「扫不到」时先做 7 次只有提示段的扫（每次 90 ms~2 s）才轮到全量，
        // 而提示段扫回 `None` 已经说明对象不在那个窗口里 —— 那 7 次注定是空转。
        // 现在一次 `scan()` 内部就会「提示 → 放宽 → 全量」走完（见 `scan`），
        // 间隔由时间闸兜住：中局每 3 s 最多一趟全量，扫空了也不会连续空转。
        // **「盟约层数整张全 0」这条重扫必须换一份对象**（ADR-0138）：提示窗口就是刚被否掉
        // 那份所在的区段，先扫提示必然又捡回它（2026-12-09 18:03~18:11 连撞五次，R1~R4 层数全空）。
        // 所以这一趟跳过提示档、直接全量，并顺带把那份地址临时挡掉（`REJECTED_STATUS`）。
        let zero_bonds_scan = last_why().contains("盟约层数整张全 0");
        const FULL_SCAN_GAP_MS: u64 = 3_000;
        let allow_full = !had_identity
            || hint.is_empty()
            || zero_bonds_scan
            || last_full_scan
                .map(|t| t.elapsed().as_millis() as u64 >= FULL_SCAN_GAP_MS)
                .unwrap_or(true);
        // 这一趟给 `scan` 的提示：要换对象时给空，逼它走全量
        let scan_hint: &[(usize, usize)] = if zero_bonds_scan { &[] } else { &hint };
        // 本局信息对象也跨重扫保留：缓存被清掉时它照样能用（`scan_scope` 里会验对象头 + 类名）
        let prev_center = reuse_center.or_else(|| {
            cached
                .as_ref()
                .and_then(|c| c.center_addr.map(|a| (a, c.center_class)))
        });
        // 扫描**开始**也记一行：只有「结束」那一行的话，扫到一半卡住 / 线程死掉都只能靠猜
        crate::log_line(
            app,
            &format!(
                "[scan] 开始 提示 {} 段 允许全量={} 字符串={}{}",
                scan_hint.len(),
                allow_full,
                if reuse_strings.as_ref().is_some_and(|s| !s.is_empty()) { "有" } else { "无" },
                if zero_bonds_scan { "（层数全 0 → 强制全量换对象）" } else { "" }
            ),
        );
        let mut stat = ScanStat::default();
        let raw = scan(
            proc.handle,
            reuse_anchor,
            reuse_sd,
            reuse_proto,
            &mut reuse_strings,
            Some(scan_hint),
            prev_center,
            allow_full,
            // 「没扫到服务端状态」这条重扫：提示档没有状态对象就不算命中（ADR-0150）
            no_status_scan,
            &mut stat,
        );
        let scanned_ms = t0.elapsed().as_millis() as u64;
        // 这一趟的成本（ADR-0137）：`[scan]` 行是判断「卡顿是不是扫堆造成的」的第一手证据。
        if stat.full {
            last_full_scan = Some(Instant::now());
        }
        if stat.anchor != 0 {
            reuse_anchor = stat.anchor;
        }
        crate::log_line(
            app,
            &format!(
                "[scan] {} 段={} {:.1} MB 遍={} 命中={} 状态={} 链={} 类={} 协议={} 状态名={} 状态选={} 锚=0x{:X} {} ms{}",
                if stat.full { "全量" } else { "提示/放宽" },
                stat.segs,
                stat.mb,
                stat.pass,
                stat.hits,
                stat.status,
                stat.status_chain,
                stat.status_exact,
                stat.proto,
                stat.status_named,
                if stat.status_pick_addr != 0 {
                    format!("0x{:X}", stat.status_pick_addr)
                } else {
                    "-".to_string()
                },
                stat.anchor,
                scanned_ms,
                if allow_full { "" } else { "（禁全量）" }
            ),
        );

        // 「服务端状态没扫到」这条重扫：**每次都记一行它到底扫回了什么**（一行 ≈ 20 s 一次），
        // 这样下次再卡住时，日志直接回答「是提示窗口盖不住 / 全量也没找到 / 找到了又被闸门拒」。
        if no_status_scan {
            let brief = match raw.as_ref() {
                Some((f, _, _, _)) => format!(
                    "场景={} 根={} DataCenter={} 服务端状态={}",
                    f.scene_addr.is_some(),
                    f.battle_scene.is_some(),
                    f.center.is_some(),
                    f.status_addr.is_some()
                ),
                None => "扫不到（None）".into(),
            };
            crate::log_line(
                app,
                &format!(
                    "[nostatus] 第 {} 次重扫（全量={} 提示 {} 段 · {} ms）→ {brief}",
                    no_status_misses + 1,
                    // 这一趟**实际**跑没跑全量（不是时间闸的取值）：ADR-0150 之后，
                    // 「没状态」的重扫会绕过 `allow_full` 直接全量，这里要如实写。
                    stat.full,
                    hint.len(),
                    scanned_ms
                ),
            );
            match raw.as_ref() {
                Some((f, _, _, _)) if f.status_addr.is_some() => no_status_misses = 0,
                _ => no_status_misses = no_status_misses.saturating_add(1),
            }
        }

        // 只有排期表、**没有本局身份**（`SceneGameData` / `AutoChessBattleSceneStatus` /
        // `AutoChessDataCenter`）= 上一局留下的残骸（2026-11-24 实机踩到：在对局外点「启动」，
        // 扫到的是上一局的表 —— 对象还活着、行也读得出来，于是 HUD 一直画着上一局的排期，
        // 而且 `total > 0` 让 poll 永远不重扫）。宁可空着，也不拿上一局的数冒充这一局。
        //
        // 2026-11-26 补：**`AutoChessDataCenter` 也算身份**。用户报「匹配到人到选择策略完成这一段
        // HUD 没有正常更新，进对局以后才有数据」—— 那一段 `SceneGameData` / 状态对象都还没建出来，
        // 整局的身份只有 DataCenter 有（ADR-0055）。它原来不在这个白名单里，于是扫到了也被当残骸
        // 丢掉，一直要等进对局才出数据。DataCenter 的新鲜度由 `scan_scope` 的
        // `center_fresh`（`forceEndTime == 0`）把关，上一局那一份过不了闸。
        // 【脏数据闸门】**已经落过盘的那一局，绝不再当成「本局」采用**。
        //
        // 用户 2026-11-26 在「匹配到人 / 选策略」那屏看到的脏数据就是它：上一局结算完、对象还在
        // 内存里活着（`SceneGameData` / 状态对象 / 排期表全在，`state=7 结算 round=15`），
        // 这时再点「启动」→ 重扫 → 扫到的还是上一局那一坨 → 身份白名单一看 scene/status 都在，
        // 就当成本局采用了。于是新一局的匹配屏上画着上一局的「首领 boss_6 / 排期 113 行 / R15 结算」。
        //
        // 判据用 `matches/saved-seeds.tsv`（ADR-0052 那份「一局一份盘」的账）：**这个 seed 已经落过盘**
        // = 这局结束了，扫描结果一律丢掉。它落盘、跨进程都在，比内存里的 `DONE_SEED` 更耐重启。
        let saved_seeds = saved_match_identity(app);
        let mut stale_saved = false;
        let mut stale_seed: i32 = 0;
        let raw = raw.filter(|(f, _, _, _)| {
            let seed = f.scene.as_ref().map(|s| s.stage_seed).unwrap_or(0);
            if seed != 0 && saved_seeds.iter().any(|s| *s == seed) {
                stale_saved = true;
                stale_seed = seed;
                if last_scan_sig != "stale-seed" {
                    last_scan_sig = "stale-seed".into();
                    crate::log_line(
                        app,
                        &format!("扫描：丢掉已落盘的上一局（seed={seed}，saved-seeds.tsv 里有）"),
                    );
                }
                return false;
            }
            true
        });
        // 上一局的状态对象还活着：先把它的 `status_addr` 摘掉，再算本局身份（ADR-0072）。
        let raw = raw.map(|(mut f, x, y, z)| {
            if let Some(sa) = f.status_addr {
                if let Some(st) = read_status(proc.handle, sa) {
                    if status_before_match(st.state, st.force_end, now_secs(), MATCH_START_AT.load(Ordering::SeqCst)) {
                        f.status_addr = None;
                    }
                }
            }
            (f, x, y, z)
        });
        // 本局身份至少要有场景 / 状态 / 根对象 / 本局信息之一。
        // **旁路**：不管这一趟采不采用，先把「4 位玩家的静态资料」候选留一份。
        // 匹配到人 / 选策略那一段只有它在（场景 / 状态 / 根对象都还没建），
        // 但它不能参与身份判定（上一局那 4 份还活着，会污染重扫）。见 `LiveLobbyPlayer`。
        let lobby_src: Vec<(usize, u64)> = raw
            .as_ref()
            .map(|(f, _, _, _)| f.static_players.clone())
            .unwrap_or_default();
        let found = raw.filter(|(f, _, _, _)| {
            f.scene_addr.is_some()
                || f.status_addr.is_some()
                || f.battle_scene.is_some()
                || f.center.is_some()
        });

        // 【诊断】扫完把「命中了什么身份」写一行进 `app.log`（只在组合变化时写，不刷屏）。
        // 用户 2026-11-26 报「匹配到人 → 选策略还是没读出来」，光看 HUD 分不清是
        // 「没扫到」/「扫到了被闸门丢」/「扫到了、只是那一段本来没有这些字段」——这一行能分清。
        {
            let sig = match &found {
                None => "none".to_string(),
                Some((f, _, _, _)) => format!(
                    "scene={} status={} root={} center={} self={} static={}",
                    f.scene_addr.is_some(),
                    f.status_addr.is_some(),
                    f.battle_scene.is_some(),
                    f.center.is_some(),
                    f.self_addr.is_some(),
                    f.static_players.len()
                ),
            };
            if sig != last_scan_sig {
                last_scan_sig = sig.clone();
                crate::log_line(&app, &format!("扫描：{sig}（提示 {} 段）", hint.len()));
            }
        }

        if found.is_none() {
            // **扫到的只有「已经落过盘的那一局」= 这一局真的结束了**。
            //
            // 用户 2026-11-26：「打完结算了，hud 的游戏状态还显示首领战。」—— 结算落盘之后那一坨
            // 对象还在内存里活着（`state=6 首领战` 的最后值），扫描一直被上面那道种子闸门丢掉，
            // 于是落进下面「本局对象刚重建」那一支：**不清屏、连试 40 拍**，HUD 就冻在首领战上。
            // 现在这一支直接当成「本局收工」：清状态 + 写 done + 停线程，与结算自动停同一条路。
            //
            // ⚠️ **只有「我们正在读的那一局」刚结束才收工**。扫到的若是更早那局的遗留
            // （比如新一局还没建出对象、上一局那一坨还在），那是「还没读到本局」，不是「打完了」——
            // 这时关掉扫描就是用户报的「读到旧数据导致错误关闭」。那种情况走下面的 idle 分支，
            // 按退避继续重试（下一局的对象一出现就会被读到）。
            let ended_ours = stale_saved && last_seed != 0 && stale_seed == last_seed;
            if ended_ours {
                // 线程收工；状态由外层统一落一次（ADR-0213）。
                return Ok(WorkerEnd::Done(DoneKind::AlreadySaved { scanned_ms }));
            }
            // 全量扫都没找到：这一轮的**区段提示**不再可信，下一拍从零开始。
            //
            // **字符串集合不再跟着丢**（ADR-0137）：它是「堆里所有 `enemy_`/`mode_`/`band_`
            // 字符串对象」的地址集，是全局资源、跨局不变；真正会坏的是**收不全**的那种集合
            // （以前只在一段提示区段上收，收完还塞进缓存）。现在收就收全堆，所以留着它只赚不赔。
            // 只有「连着两趟全量都命中 0 条」才认为它过期（客户端热更 / 进程内重建），下一趟重收。
            if allow_full {
                reuse_hint.clear();
                if stat.full && stat.hits == 0 {
                    empty_full_scans = empty_full_scans.saturating_add(1);
                    if empty_full_scans >= 2 {
                        reuse_strings = None;
                        empty_full_scans = 0;
                        crate::log_line(
                            &app,
                            "扫描：连着两趟全量一条都没命中 → 重收字符串集合（下一趟会多读一遍堆）",
                        );
                    }
                } else if stat.hits > 0 {
                    empty_full_scans = 0;
                }
            }
            // 对局中（拿到过本局身份）：这一拍多半只是对象在重建 —— **不清屏**，1 s 后再来。
            // 最多连试 40 次（约 40 s），之后回到正常退避，免得换了局 / 退了游戏还在这里空转。
            //
            // ⚠️ 但**上一拍已经是「结算 / 结束」**时不许再留旧屏：那说明这一局真的打完了，
            // 留着就是「打完还显示首领战」。直接清掉（走下面的 idle 分支）。
            let ended = snapshot_now()
                .status
                .as_ref()
                .map(|s| s.state == 7 || s.state == 8)
                .unwrap_or(false);
            if had_identity && !ended && identity_misses < 40 {
                identity_misses = identity_misses.saturating_add(1);
                // **这段等待里也要照常推一拍**（ADR-0134）：表读不出来 ≠ 状态读不出来。
                // 2026-12-08 23:41 那局 R2 就是这样：客户端的排期表在开打那一刻被清空、
                // 重扫连试 102 s 全 `扫描：none`，而这里只 `publish` 一下旧快照就等 1 s，
                // 于是**阶段 / 回合 / 权威出怪行一次都没再读**，看板整段停在 R1 的卡片上
                // （用户：「第二回合出怪没更新，还是第一回合的」）。缓存里的 `status_addr`
                // 一直可读，poll 一拍就能把回合与 `status.roundEnemies` 并进看板。
                if let Some(c) = cached.as_mut() {
                    let _ = poll(app, my_epoch, proc.handle, c);
                }
                with_state(|s| {
                    s.phase = "scanning".into();
                    s.scanned_ms = scanned_ms;
                    s.note = Some("本局对象刚重建，正在重扫（上一份数据先留着）…".into());
                });
                publish(app);
                if wait_ms(1_000, my_epoch) {
                    return Ok(WorkerEnd::Stopped);
                }
                continue;
            }
            identity_misses = 0;
            fails = fails.saturating_add(1);
            // **扫不到的自我恢复 + 心跳**（用户 2026-11-30：一整局 21 分钟一条读数都没有）。
            //
            // 以前这里一声不响：`sig` 一直是 `none`，日志只在变化时写，于是「一直在扫但扫不到」
            // 和「线程早停了」在日志里长得一模一样。现在每 10 次失败写一行心跳，写明 pid /
            // 提示段数 / 是否全量；每 5 次失败强制把提示与字符串缓存清掉，下一趟必定全量重收
            // —— 上一局残留的字符串集合会把新一局的锚点全带偏，这在这种「空转一整局」里最常见。
            if fails % 5 == 0 {
                // 只清区段提示；字符串集合留着（ADR-0137：它是全堆收的全局资源，不该每 5 次重收）
                reuse_hint.clear();
            }
            if fails % 10 == 0 {
                crate::log_line(
                    app,
                    &format!(
                        "扫描仍无本局身份：第 {fails} 次（pid={pid} 提示 {} 段 上次重扫原因：{}）",
                        hint.len(),
                        {
                            let w = last_why();
                            if w.is_empty() { "（还没扫过）".into() } else { w }
                        }
                    ),
                );
            }
            // 「还没采用本局」这一段：把 4 位玩家（昵称 + 策略）单独推出去。
            // 用户 2026-11-27：「准备阶段服务器的数据应该下发了，但 hud 依然没有更新可更新的数据」
            // —— 那一段确实读得到「跟谁打 / 各自什么策略」，只是不该走身份那条路。
            if !lobby_src.is_empty() {
                let rows: Vec<LiveLobbyPlayer> = read_static_players(proc.handle, &lobby_src)
                    .into_iter()
                    .map(|(uid, name, band)| LiveLobbyPlayer { uid, name, band })
                    .collect();
                if !rows.is_empty() {
                    crate::log_line(&app, &format!("大厅/选策略：读到 {} 位玩家（旁路，不算本局身份）", rows.len()));
                    with_state(|s| {
                        s.lobby_players = rows;
                    });
                    publish(app);
                }
            }
            let note = format!(
                "还没读到本局数据（大厅阶段确实没有；确认本局信息 / 选策略那一屏起就能读到首领与禁用盟约）—— {} 秒后重试〔上次重扫原因：{}〕",
                backoff_ms(fails) / 1000,
                {
                    let w = last_why();
                    if w.is_empty() { "（还没扫过）".to_string() } else { w }
                }
            );
            with_state(|s| {
                *s = crate::snapshot::waiting(std::mem::take(s), note, scanned_ms);
            });
            publish(app);
            // **刚进对局那一段用 1 s 快重试**（用户 2026-11-30：「第一回合敌人数据出现得很晚」）：
            // 300 到达时对局对象还没建出来，第一趟全量扫必然是 none；指数退避会把第一回合的数据
            // 拖到 60 s 以后（实机 05:15 那局：300 → 66 s 才读到 R1）。`fails <= 60` 覆盖进局头
            // 一分钟，之后才回到正常退避，免得大厅里一直空转刷 CPU。
            let wait = if fails <= 60 { 1_000 } else { backoff_ms(fails) };
            if wait_ms(wait, my_epoch) {
                return Ok(WorkerEnd::Stopped);
            }
            continue;
        }

        let (mut found, hint, strings, _stat) = found.unwrap();
        // 扫描没把状态对象选出来（候选被截 / 类名没对上）时，用服务静态链补一份（ADR-0247）。
        // 这条链已经过同一套采用闸门；拿不到就对后续逻辑零影响。
        if found.status_addr.is_none() {
            if let Some((va, cls)) = status_from_service_chain(proc.handle) {
                found.status_addr = Some(va);
                found.status_class = cls;
                crate::log_line(&app, &format!("[status] 扫描未选中，静态链补到 0x{va:X}"));
            }
        }
        // 诊断（ADR-0247）：扫描采用后看一眼服务静态链能不能用、与扫描选中的是否同一份。
        // 每趟采用写一行（一局十来行），用来确认静态链在真实进程里一直可用。
        match status_from_service_chain(proc.handle) {
            Some((va, cls)) => crate::log_line(
                &app,
                &format!(
                    "[status] 静态链可用 0x{va:X}（扫描{}）",
                    if found.status_addr == Some(va) && found.status_class == cls {
                        "一致"
                    } else {
                        "不一致"
                    }
                ),
            ),
            None => crate::log_line(&app, "[status] 静态链当前不可用"),
        }
        // **只扫到状态对象**（场景 / 根对象都不在）：提示区段多半已经过期 —— 新对象在别的区段，
        // 而那个「还活着的旧状态」会让 `identity_misses` 永远归零、`allow_full` 永远为假，
        // 于是 HUD 冻在某一回合直到这一局结束（2026-11-28 21:29 实机：R10 冻了 29 分钟）。
        //
        // 处置：清掉提示，**立刻全量再扫一遍**（几秒）。连试 3 次仍只有状态对象就认了
        // （R15 首领战那种场景对象本来就会消失，不能一直全量扫）。
        let strong = found.scene_addr.is_some() || found.battle_scene.is_some();
        if should_retry_weak_scan(
            had_strong,
            strong,
            found.status_addr.is_some(),
            found.center.is_some(),
            weak_scans,
        ) {
            weak_scans = weak_scans.saturating_add(1);
            reuse_hint.clear();
            reuse_strings = None;
            cached = None;
            cache_put(None);
            why("只扫到状态对象（场景 / 根对象没了）");
            crate::log_line(
                &app,
                &format!("重扫：只扫到状态对象（第 {weak_scans} 次）→ 清提示、全量再扫一遍"),
            );
            with_state(|s| s.note = Some("场景 / 根对象没了，正在全量重扫…".into()));
            publish(app);
            if wait_ms(100, my_epoch) {
                return Ok(WorkerEnd::Stopped);
            }
            continue;
        }
        if strong {
            had_strong = true;
            weak_scans = 0;
        }
        fails = 0;
        identity_misses = 0;
        // 采用本局后，旁路那份「大厅 4 位玩家」就该退场（对局记录里已经有更完整的了）
        with_state(|s| {
            if !s.lobby_players.is_empty() {
                s.lobby_players.clear();
            }
        });
        // 记下「我们正在读的是哪一局」：结算收工只认它，别的遗留一概不动扫描（见 `last_seed`）
        if let Some(seed) = found.scene.as_ref().map(|s| s.stage_seed) {
            if seed != 0 {
                last_seed = seed;
            }
        }
        had_identity = found.scene_addr.is_some()
            || found.status_addr.is_some()
            || found.center.is_some();
        with_state(|s| {
            s.scanned_ms = scanned_ms;
            let cls = [found.scene_class, found.status_class, found.center_class]
                .into_iter()
                .find(|c| *c != 0)
                .unwrap_or(0);
            s.class_addr = Some(format!("0x{cls:X}"));
        });
        // 记下「元数据锚点 + 根对象」给下一趟重扫（ADR-0137）：这两样一丢，扫描就要重新全堆找
        if found.scene_class != 0 {
            reuse_anchor = found.scene_class;
        } else if found.status_class != 0 {
            reuse_anchor = found.status_class;
        } else if found.center_class != 0 {
            reuse_anchor = found.center_class;
        }
        if let (Some(sd_va), sd_cls) = (found.battle_scene, found.battle_scene_class) {
            if sd_cls != 0 {
                reuse_sd = Some((sd_va, sd_cls));
            }
        }
        if let Some(pa) = found.proto_addr {
            reuse_proto = Some((pa, found.proto_class, found.proto_is_allstate));
        }
        if let (Some(c_va), c_cls) = (found.center, found.center_class) {
            if c_cls != 0 {
                reuse_center = Some((c_va, c_cls));
            }
        }
        cached = Some(Cache {
            pid,
            status_addr: found.status_addr,
            status_class: found.status_class,
            proto_addr: found.proto_addr,
            proto_class: found.proto_class,
            proto_is_allstate: found.proto_is_allstate,
            scene_addr: found.scene_addr,
            scene_class: found.scene_class,
            center_addr: found.center,
            center_class: found.center_class,
            self_addr: found.self_addr,
            self_class: found.self_class,
            runtime_players: found.runtime_players,
            static_players: found.static_players,
            runtime_dict: found.runtime_dict,
            runtime_dict_class: found.runtime_dict_class,
            sd: found.battle_scene,
            sd_class: found.battle_scene_class,
            hint,
            strings,
        });
        cache_put(cached.clone());
    }
}

/// **这一回合刚被否掉的状态对象**：`(地址, 回合, 失效时刻 ms)`（ADR-0138）。
///
/// 「层数整张全 0」那条兜底会丢掉状态对象再重扫，但重扫先扫提示窗口、而提示窗口正是这个对象
/// 所在的区段 —— 于是又把它捡回来，五次空转（2026-12-09 18:03~18:11 实机）。
/// 这里记住它，让**紧跟着的那一趟**选型跳过它；6 s 后自动放行（载荷可能晚一点才写进去，
/// 一直挡着反而会让这个回合彻底没有状态对象）。
static REJECTED_STATUS: Mutex<Option<(usize, i32, u64)>> = Mutex::new(None);

/// 记下「这个地址这一回合先别用」（6 s）。
#[cfg(target_os = "windows")]
fn reject_status(va: usize, round: i32) {
    if va != 0 && (1..=15).contains(&round) {
        *REJECTED_STATUS.lock().unwrap_or_else(|e| e.into_inner()) =
            Some((va, round, now_ms() + 6_000));
    }
}

/// 这个地址这一刻是不是被否掉了。
#[cfg(target_os = "windows")]
fn status_rejected(va: usize, round: i32) -> bool {
    let g = REJECTED_STATUS.lock().unwrap_or_else(|e| e.into_inner());
    match *g {
        Some((rva, rround, until)) => rva == va && rround == round && now_ms() < until,
        None => false,
    }
}

/// 本进程里 `AutoChessBattleSceneStatus` 的 `Il2CppClass*`（0 = 还不知道）。
///
/// 为什么需要它（ADR-0149）：2026-12-10 03:0x 那局，状态对象就在堆里、形状全过，但
/// 普通候选按「形状」收满上限（现为 100,000/线程，ADR-0246）之后真身会被截掉；链上那批又因为客户端状态**滞后一拍**
/// （对象 `state=2`、链上 `state=3`）匹配不上 —— 整局 `状态名=0 链=0 状态选=-`。
/// 类指针在一个进程里是稳定的（01:59 与 03:00 两局都是 `0x3185800D0`），所以记住它，
/// 让「首字 == 它」的对象单独收、不设上限，真身就再也不会被截掉。
static STATUS_CLASS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// `AutoChessBattleSceneChangeStatusDn`（302）与 `AutoChessBattleSceneAllStateSyncDn`（300）的
/// `Il2CppClass*`（0 = 还不知道；ADR-0152）。
///
/// 这两个协议对象是**按局缓存**的（`ProtocolRegistry.m_protocols`，每 ID 一个实例）：
/// - `ChangeStatusDn.sceneStatus@0x18` → 当前那份 status（每拍 302 原地 Read）；
/// - `AllStateSyncDn.allStateSyncData@0x18`（结构体）→ `sceneDetail@0x48` → 初始那份 status。
/// 找到协议对象就等价于找到了状态对象，不用再在 6 万个形状候选里猜。
static PROTO_CLASS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static ALLSTATE_CLASS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// `AutoChessService`（`Torappu.UI.AutoChess.Server`）的 `Il2CppClass*`（0 = 还不知道；ADR-0247）。
///
/// 服务静态单例链的入口：类 → 父类 → 父类（服务核心基类）的 `static_fields` 第 0 格就是
/// 活着的服务实例；从它沿 服务 → 模式 → 战斗服务 → 消息处理器 → 协议套件 → 协议列表
/// 可以点读到当前那份 `AutoChessBattleSceneStatus`，不扫堆。
static SERVICE_CLASS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// `ChangeStatusDn` 上的 `sceneStatus` 槽。
const PROTO_STATUS_OFF: usize = 0x18;
/// `AllStateSyncDn.allStateSyncData`（结构体，内联）上的 `sceneDetail` 槽。
const ALLSTATE_DATA_OFF: usize = 0x18;
const ALLSTATE_SCENE_DETAIL_OFF: usize = 0x48;
const ALLSTATE_STATUS_OFF: usize = ALLSTATE_DATA_OFF + ALLSTATE_SCENE_DETAIL_OFF;

/// 类指针的跨 HUD 重启缓存（ADR-0152；ADR-0247 加了服务类）：写 `%APPDATA%/<id>/classes.txt`。
///
/// 为什么可以持久化：类指针只在**游戏进程重启**后才变；HUD 重启不换游戏，缓存里那四个
/// 地址仍然有效。读回来先按类名逐个验，验不过就当没读到（退回按名字认，约 5 s）。
const CLASS_CACHE_FILE: &str = "classes.txt";
static CLASS_CACHE_SAVED: Mutex<Option<(u64, u64, u64, u64)>> = Mutex::new(None);
/// 已经为哪个游戏 pid 读过 `classes.txt`（每个进程只读一次；换进程 = 游戏重启 = 重读+重认）
static CLASS_CACHE_PID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

#[cfg(target_os = "windows")]
fn is_status_class(h: w::Handle, cls: u64) -> bool {
    w::class_name(h, cls).as_deref() == Some("AutoChessBattleSceneStatus")
}

#[cfg(target_os = "windows")]
fn is_proto_class(h: w::Handle, cls: u64) -> bool {
    w::class_name(h, cls).as_deref() == Some("AutoChessBattleSceneChangeStatusDn")
}

#[cfg(target_os = "windows")]
fn is_allstate_class(h: w::Handle, cls: u64) -> bool {
    w::class_name(h, cls).as_deref() == Some("AutoChessBattleSceneAllStateSyncDn")
}

#[cfg(target_os = "windows")]
fn is_service_class(h: w::Handle, cls: u64) -> bool {
    if w::class_name(h, cls).as_deref() != Some("AutoChessService") {
        return false;
    }
    // 同名候选不止一个：真正的服务类命名空间是 `Torappu.UI.AutoChess.Server`
    w::rd_u64(h, cls as usize + 0x18)
        .and_then(|p| read_cstr(h, p, 96))
        .map(|ns| ns.contains("AutoChess.Server"))
        .unwrap_or(false)
}

fn render_classes(status: u64, proto: u64, allstate: u64, service: u64) -> String {
    format!(
        "status=0x{status:X}\nproto=0x{proto:X}\nallstate=0x{allstate:X}\nservice=0x{service:X}\n"
    )
}

fn parse_classes(s: &str) -> (u64, u64, u64, u64) {
    let mut out = (0u64, 0u64, 0u64, 0u64);
    for line in s.lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        let v = v.trim();
        let Ok(x) = u64::from_str_radix(v.trim_start_matches("0x"), 16) else { continue };
        match k.trim() {
            "status" => out.0 = x,
            "proto" => out.1 = x,
            "allstate" => out.2 = x,
            "service" => out.3 = x,
            _ => {}
        }
    }
    out
}

#[cfg(target_os = "windows")]
fn classes_path() -> Option<std::path::PathBuf> {
    crate::instance::paths().map(|p| p.dir.join(CLASS_CACHE_FILE))
}

/// 读回上次缓存的类指针；逐个用类名验，验不过就当没读到（游戏重启过）。
///
/// 返回通过校验的个数（0~4）。调用方写一行 `[proto]` 进 `app.log` —— 以前这里是
/// `eprintln!`，GUI 下 stderr 没人接，等于没有证据（2026-12-10 用户问「读回生效了吗」时
/// 只能靠 classes.txt 的 mtime 和首扫耗时反推）。
#[cfg(target_os = "windows")]
fn load_classes(h: w::Handle) -> usize {
    let Some(path) = classes_path() else { return 0 };
    let Ok(s) = std::fs::read_to_string(&path) else { return 0 };
    let (st, pr, al, sv) = parse_classes(&s);
    let mut n = 0;
    if st != 0 && is_status_class(h, st) {
        STATUS_CLASS.store(st, Ordering::SeqCst);
        n += 1;
    }
    if pr != 0 && is_proto_class(h, pr) {
        PROTO_CLASS.store(pr, Ordering::SeqCst);
        n += 1;
    }
    if al != 0 && is_allstate_class(h, al) {
        ALLSTATE_CLASS.store(al, Ordering::SeqCst);
        n += 1;
    }
    if sv != 0 && is_service_class(h, sv) {
        SERVICE_CLASS.store(sv, Ordering::SeqCst);
        n += 1;
    }
    if n > 0 {
        *CLASS_CACHE_SAVED.lock().unwrap_or_else(|e| e.into_inner()) = Some((st, pr, al, sv));
    }
    n
}

/// 把当前四个类指针写回缓存；只在值变化且都能验过类名时写。
#[cfg(target_os = "windows")]
fn save_classes(h: w::Handle) {
    let st = STATUS_CLASS.load(Ordering::SeqCst);
    let pr = PROTO_CLASS.load(Ordering::SeqCst);
    let al = ALLSTATE_CLASS.load(Ordering::SeqCst);
    let sv = SERVICE_CLASS.load(Ordering::SeqCst);
    if st == 0 && pr == 0 && al == 0 && sv == 0 {
        return;
    }
    if (st != 0 && !is_status_class(h, st))
        || (pr != 0 && !is_proto_class(h, pr))
        || (al != 0 && !is_allstate_class(h, al))
        || (sv != 0 && !is_service_class(h, sv))
    {
        return;
    }
    let cur = (st, pr, al, sv);
    {
        let g = CLASS_CACHE_SAVED.lock().unwrap_or_else(|e| e.into_inner());
        if *g == Some(cur) {
            return;
        }
    }
    let Some(path) = classes_path() else { return };
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, render_classes(st, pr, al, sv)).is_err() {
        return;
    }
    if std::fs::rename(&tmp, &path).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return;
    }
    *CLASS_CACHE_SAVED.lock().unwrap_or_else(|e| e.into_inner()) = Some(cur);
}

/// 上一次「按名字认状态类指针」的时刻（毫秒；ADR-0149）。
///
/// 认一次要走「全堆找名字串 + 名字串 ±64 MB 找指向它的槽」，比一趟提示扫贵得多，
/// 所以只在**全量档**、且 60 s 内没试过时做（认出来之后就再也不做了）。
static LAST_STATUS_CLASS_TRY_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// **最近一次「只找状态对象」的尝试时刻**（毫秒；ADR-0137）。
///
/// 这一路是在 `Poll::Rescan` 里先走的便宜方案：找到就把地址接回缓存、不做全量扫。
/// 加节流是为了防「接回 → 被 `cache_invalid` 拒 → 再接回」这种来回 ——
/// 5 s 内只试一次，试不到就老实退回完整重扫。
#[cfg(target_os = "windows")]
static LAST_STATUS_ONLY_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// **最近一次成功读到的 `AutoChessDataCenter`**（地址 + 类指针，ADR-0123）。
///
/// 为什么要跨 `poll` 调用保留：`center_addr` 是换阶段重建 / 增量扫描没命中时最先掉的东西，而输出卡、
/// 领袖榜、每位玩家的领袖伤害全挂在它上面 —— 掉了就是整块空一到两分钟。沿用前必须同时满足
/// 「该地址的对象头仍是这个类」和「它的 `stageRandomSeed` 与本局场景 seed 相同」，别的局的旧对象进不来。
#[cfg(target_os = "windows")]
static LAST_CENTER: Mutex<Option<(usize, u64)>> = Mutex::new(None);

#[cfg(target_os = "windows")]
fn last_center_set(v: (usize, u64)) {
    *LAST_CENTER.lock().unwrap_or_else(|e| e.into_inner()) = Some(v);
}

#[cfg(target_os = "windows")]
fn last_center_get() -> Option<(usize, u64)> {
    *LAST_CENTER.lock().unwrap_or_else(|e| e.into_inner())
}

/// **同一局同一回合最后一次非空的输出表**（`stageSeed, round, rows`，ADR-0123）。
///
/// 客户端换视角 / 重建字典时会有一两拍读到空表，按住上一份就不会闪；换局（seed 变）或换回合
/// 一律不沿用，免得把上一局 R15 的数画到这一局头上。
#[cfg(target_os = "windows")]
static LAST_CHAR_OUTPUT: Mutex<(i32, i32, Vec<LiveCharOutput>)> = Mutex::new((0, 0, Vec::new()));

/// 上行 step action 的累计，按 `(seed, round)` 归并（ADR-0204 §9）。
///
/// `netsniff` 那侧只按 `(player, inst)` 累加（它不知道回合），回合归并放在这里：
/// 换局 / 换回合就把桶清掉 —— 否则 R14 的数会串到 R15 头上。
#[cfg(target_os = "windows")]
static BOSS_HITS_ACC: Mutex<(i32, i32, Vec<LiveBossHit>)> = Mutex::new((0, 0, Vec::new()));

/// 本回合领袖是不是已经倒了（`(seed, round, 见过活着, 已倒)`）。
///
/// 倒了之后客户端还会继续上报几秒的击（打尸体 / 收尾），服务端**不再记账** ——
/// 2026-12-14 00:40 那局 R15 就是最后 3 s 多算了约 8 万（ADR-0204 §14）。
#[cfg(target_os = "windows")]
static BOSS_DEAD: Mutex<(i32, i32, bool, bool)> = Mutex::new((0, 0, false, false));

/// 领袖倒了之后被丢弃的击数（只给日志看）。
#[cfg(target_os = "windows")]
static BOSS_DEAD_DROPPED: Mutex<i64> = Mutex::new(0);

/// **换回合时丢掉的上行击数**（只给日志看，ADR-0204 §18）。
///
/// `netsniff` 只按 `(player, inst)` 累加、不知道回合；扫堆 / 重扫那几秒没人 `take`，
/// 里面会攒下**上一场最后几击**。这些击如果落进新回合的桶，就会在输出卡上多出
/// 「上一回合才有的干员 / `#实例号`」那种残留行 —— 所以换回合一律丢，只留计数。
#[cfg(target_os = "windows")]
static BOSS_STALE_DROPPED: Mutex<i64> = Mutex::new(0);

/// 按血条判断「本回合领袖已经倒了」：见过 >1% 之后又读到 0%，才算倒了。
#[cfg(target_os = "windows")]
fn boss_died(seed: i32, round: i32, ratio: f32) -> bool {
    let mut g = BOSS_DEAD.lock().unwrap_or_else(|e| e.into_inner());
    if g.0 != seed || g.1 != round {
        *g = (seed, round, false, false);
        *BOSS_DEAD_DROPPED.lock().unwrap_or_else(|e| e.into_inner()) = 0;
    }
    if ratio > 0.01 {
        g.2 = true;
    } else if g.2 && ratio >= 0.0 && ratio <= 0.001 {
        g.3 = true;
    }
    g.3
}

/// **换回合时回填给上一回合的那份击**（`(round, rows)`，ADR-0204 §18）。
///
/// `netsniff` 只按 `(player, inst)` 累加、不知道回合；换桶那一拍取到的这一批
/// 是**上一回合最后几击**。它们不该进新回合（否则输出卡挂着上一回合的残留行），
/// 也不该扔（记录页上一回合的「对领袖」会短一截）—— 所以先回填给上一回合，
/// `poll` 在下一拍把它交给记录本。换局（`seed` 变了）才真的丢。
#[cfg(target_os = "windows")]
static BOSS_HITS_FLUSH: Mutex<Option<(i32, Vec<LiveBossHit>)>> = Mutex::new(None);

/// 回填到上一回合的击数（只给日志看）。
#[cfg(target_os = "windows")]
static BOSS_ROLLBACK_HITS: Mutex<i64> = Mutex::new(0);

#[cfg(target_os = "windows")]
fn take_boss_flush() -> Option<(i32, Vec<LiveBossHit>)> {
    BOSS_HITS_FLUSH.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// 把一帧上行击并进某个桶：同一 `(player, inst)` 累加，新棋子开一行。
#[cfg(target_os = "windows")]
fn merge_boss_hit(rows: &mut Vec<LiveBossHit>, h: &crate::netsniff::BossHit) {
    match rows.iter_mut().find(|e| e.player == h.player && e.inst == h.inst) {
        Some(e) => {
            e.damage += h.damage;
            e.hits += h.hits;
            if h.max_hit > e.max_hit {
                e.max_hit = h.max_hit;
            }
            for i in 0..16 {
                e.buckets[i] += h.buckets[i];
            }
            for i in 0..4 {
                e.by_src[i] += h.by_src[i];
            }
        }
        None => rows.push(LiveBossHit {
            player: h.player,
            inst: h.inst,
            damage: h.damage,
            hits: h.hits,
            by_src: h.by_src,
            max_hit: h.max_hit,
            buckets: h.buckets,
        }),
    }
}

/// **把上行那份「对领袖每一击」取过来、按回合归并**（ADR-0204 §9 / §18）。
///
/// `netsniff` 只按 `(player, inst)` 累加（它不读回合），归并放在这里：`(seed, round)` 变了就清桶，
/// 免得 R14 的数串到 R15。返回的是**本回合累计到这一拍**的完整一份。
///
/// **换回合那一拍取到的击不能进新回合**（§18）：`poll` 每回合都要重扫一次堆，重扫那几秒没人
/// `take`，`netsniff` 里攒下的是**上一场最后几击**；直接并进新回合的桶，输出卡就会在这个回合里
/// 一直挂着上一回合才有的棋子（认不出干员的就是一行 `#实例号`）—— 用户 2026-12-14 说的
/// 「输出卡偶尔有残留数据行」就是它。它们属于上一回合，所以**回填给上一回合**
/// （`BOSS_HITS_FLUSH`，记录本下一拍收），只有换局（`seed` 变了）才丢。
/// 首次调用（还没记过回合）不丢：那是本次启动后攒的，算当前回合。
#[cfg(target_os = "windows")]
fn drain_boss_hits(seed: i32, round: i32, dead: bool) -> Vec<LiveBossHit> {
    let mut fresh = crate::netsniff::take_boss_hits();
    let mut g = BOSS_HITS_ACC.lock().unwrap_or_else(|e| e.into_inner());
    // `seed == 0` = 这一拍场景没读到（不是换局）：同回合就继续用原来的桶，
    // 否则每隔几拍把这一回合已经攒下的行清一次，卡上的数会往回跳。
    let new_round = if seed == 0 { g.1 != round } else { g.0 != seed || g.1 != round };
    if new_round {
        // 记过回合才算「上一场」—— `(0, 0)` 是启动时的空桶，那几拍攒的算当前回合
        if (g.0 != 0 || g.1 != 0) && !fresh.is_empty() {
            let n: i64 = fresh.iter().map(|h| h.hits).sum();
            if seed != 0 && g.0 == seed {
                // 同局换回合：这批是**上一回合最后几击** → 回填给上一回合
                let old_round = g.1;
                for h in &fresh {
                    merge_boss_hit(&mut g.2, h);
                }
                *BOSS_HITS_FLUSH.lock().unwrap_or_else(|e| e.into_inner()) =
                    Some((old_round, g.2.clone()));
                *BOSS_ROLLBACK_HITS.lock().unwrap_or_else(|e| e.into_inner()) += n;
            } else {
                // 换局（或 seed 读不到）：上一局的不算
                *BOSS_STALE_DROPPED.lock().unwrap_or_else(|e| e.into_inner()) += n;
            }
            fresh.clear();
        }
        *g = (seed, round, Vec::new());
    }
    if dead {
        // 领袖已经倒了：客户端还在上报的这几秒不计（服务端也不记），只留个计数。
        let n: i64 = fresh.iter().map(|h| h.hits).sum();
        if n > 0 {
            *BOSS_DEAD_DROPPED.lock().unwrap_or_else(|e| e.into_inner()) += n;
        }
        return g.2.clone();
    }
    for h in &fresh {
        merge_boss_hit(&mut g.2, h);
    }
    g.2.sort_by(|a, b| {
        a.player
            .cmp(&b.player)
            .then_with(|| b.damage.cmp(&a.damage))
            .then_with(|| a.inst.cmp(&b.inst))
    });
    g.2.clone()
}

/// **上行对领袖伤害**写一行 [`bosshit`]：每玩家合计 + 前几名棋子 + `damageSrc` 分布。
///
/// 这一行就是拿来和 `[bossdmg]`（榜单前三）对着看的：榜单第一名那行的伤害，应该能在
/// 这里的某个 `inst` 上找到同量级的累计。5 s 节流。
#[cfg(target_os = "windows")]
fn log_boss_hits(
    app: &tauri::AppHandle,
    round: i32,
    state: i32,
    self_uid: i32,
    rows: &[LiveBossHit],
) {
    if rows.is_empty() {
        return;
    }
    static LAST: Mutex<Option<(i32, Instant)>> = Mutex::new(None);
    let now = Instant::now();
    let settle = state == 7;
    {
        let mut g = LAST.lock().unwrap_or_else(|e| e.into_inner());
        // 结算那一拍**不受 5 s 节流限制**：`[bosshist]` 只在 state == 7 写，被节流掉就永远看不到。
        if !settle {
            if let Some((r, at)) = *g {
                if r == round && now.duration_since(at) < Duration::from_secs(5) {
                    return;
                }
            }
        }
        *g = Some((round, now));
    }
    let total: i64 = rows.iter().map(|r| r.damage).sum();
    let mine: i64 = rows
        .iter()
        .filter(|r| r.player == self_uid)
        .map(|r| r.damage)
        .sum();
    let mut per_player: std::collections::BTreeMap<i32, i64> = std::collections::BTreeMap::new();
    let mut src: [i64; 4] = [0; 4];
    for r in rows {
        *per_player.entry(r.player).or_insert(0) += r.damage;
        for i in 0..4 {
            src[i] += r.by_src[i];
        }
    }
    let players: Vec<String> = per_player
        .iter()
        .map(|(p, d)| format!("P{p}={d}"))
        .collect();
    // **自己那一方排前面**（2026-12-13 23:46 那局：前六名全是 P2 的棋子，日志里根本看不到
    // 自己有几只、各打多少 —— 排查「上行不全」时最需要的就是这几行）。
    let mut ordered: Vec<&LiveBossHit> = rows.iter().filter(|r| r.player == self_uid).collect();
    ordered.extend(rows.iter().filter(|r| r.player != self_uid));
    let top: Vec<String> = ordered
        .iter()
        .take(8)
        .map(|r| format!("P{}#{}+{}", r.player, r.inst, r.damage))
        .collect();
    let (frames, hits, bad, big) = crate::netsniff::step_stats();
    let dropped = *BOSS_DEAD_DROPPED.lock().unwrap_or_else(|e| e.into_inner());
    let stale = *BOSS_STALE_DROPPED.lock().unwrap_or_else(|e| e.into_inner());
    let rollback = *BOSS_ROLLBACK_HITS.lock().unwrap_or_else(|e| e.into_inner());
    let shapes: Vec<String> = crate::netsniff::step_shapes(4)
        .into_iter()
        .map(|((op, k), n)| format!("{op}:{k}={n}"))
        .collect();
    crate::log_line(
        app,
        &format!(
            "[bosshit] R{round} 上行合计={total} 我={mine} | {} | {} | 来源 CH{} TR{} NO{} ?{} | 帧{frames} 击{hits} 坏{bad} 无效{big} 倒后丢{dropped} 跨回合丢{stale} 跨回合回{rollback} | 形状 {}",
            players.join(" "),
            top.join(" "),
            src[1],
            src[2],
            src[3],
            src[0],
            if shapes.is_empty() { "—".to_string() } else { shapes.join(" ") }
        ),
    );
    // 结算那一拍把**每击伤害直方图**摊开一次（ADR-0204 §12）：一天最多两个首领回合，
    // 一行一个棋子，拿来画「这一击打了多少」的分布。
    if state == 7 {
        static LAST_HIST: Mutex<i32> = Mutex::new(-1);
        let mut g = LAST_HIST.lock().unwrap_or_else(|e| e.into_inner());
        if *g == round {
            return;
        }
        *g = round;
        drop(g);
        let edges: Vec<String> = crate::netsniff::HIT_EDGES
            .iter()
            .map(|v| v.to_string())
            .collect();
        for r in rows.iter().filter(|r| r.player == self_uid).take(6) {
            let buckets: Vec<String> = r.buckets.iter().map(|v| v.to_string()).collect();
            crate::log_line(
                app,
                &format!(
                    "[bosshist] R{round} P{}#{} n={} max={} dmg={} buckets=[{}] edges=[{}]",
                    r.player,
                    r.inst,
                    r.hits,
                    r.max_hit,
                    r.damage,
                    buckets.join(","),
                    edges.join(",")
                ),
            );
        }
        // 每种 op 形状的样本参数 + TCP 空洞次数：确认「别的 op 里有没有伤害」「抓包到底丢没丢」。
        let samples: Vec<String> = crate::netsniff::shape_samples()
            .into_iter()
            .map(|((op, k), s)| {
                let one = |v: &Vec<i32>| {
                    v.iter()
                        .map(|x| x.to_string())
                        .collect::<Vec<_>>()
                        .join(",")
                };
                format!(
                    "{op}:{k}=[{}]",
                    s.iter().map(one).collect::<Vec<_>>().join(" / ")
                )
            })
            .collect();
        crate::log_line(
            app,
            &format!(
                "[shapes] R{round} gaps={} | {}",
                crate::netsniff::tcp_gaps(),
                samples.join(" · ")
            ),
        );
    }
}

/// 锁内读出来的、落盘要用的那份现场（ADR-0214）。
///
/// 锁外只处理 `pending_save` / `probe_path`：读称号、取环境、写文件、回锁提交认领。
#[cfg(target_os = "windows")]
struct BookSnapshot {
    rec: Records,
    started_at: i64,
    ended_at: i64,
    seed: i32,
    saved_path: Option<String>,
    /// 判定「可写」的认领号 + 锁外待落的草稿；`SaveClaim` 在锁外才创建（避免在锁内 panic 时自锁）。
    pending_save: Option<(u64, crate::settlement::SaveDraft)>,
    /// 磁盘索引已有、这次才发现的路径：锁外仍起落盘后称号探针。
    probe_path: Option<String>,
}

/// 点读循环。只在三种情况下返回 `Rescan`：对象没了、换局了、或者兜底时间到了。
#[cfg(target_os = "windows")]
fn poll(app: &tauri::AppHandle, my_epoch: u64, h: w::Handle, c: &mut Cache) -> Poll {
    let mut last = String::new();
    // 连续读不到 `AutoChessBattleSceneStatus` 的拍数（对局里它必然存在；见 `LAST_NO_STATUS_RESCAN`）
    let mut no_status_ticks = 0u32;
    // 链上状态有、但**服务端状态对象**没扫到的拍数（层数 / 权威出怪都在它身上；见下面 ①-1b）
    let mut no_server_status_ticks = 0u32;
    // 字典在、但连续读不出条目的拍数（20 拍 = 10 s 才重扫，见下面那段注释）
    let mut dict_empty = 0u32;
    let mut last_force_end: i64 = 0;
    // 这一趟 poll 里见过的最大回合（判「回合倒退 = 抓到旧对象」；每趟 poll 重新计）
    let mut last_round: i32 = 0;
    let mut ticks: u64 = 0;
    // **输出表 / DataCenter 的「上一份」放在静态里**（ADR-0123）：`poll()` 每趟重扫都会重新进来，
    // 局部变量活不过重扫 —— 2026-12-07 22:1x 那局 R1 就是重扫后 `center=false`、输出卡空了一整个回合。
    // 见 `LAST_CENTER` / `LAST_CHAR_OUTPUT` 的注释。
    let mut warned_center_round: i32 = 0;

    loop {
        if !alive(my_epoch) {
            return Poll::Stopped;
        }
        ticks += 1;
        if let Some(a) = c.center_addr {
            last_center_set((a, c.center_class));
        }

        // ①-0 缓存里**既没有场景、也没有状态** = 这张排期表不可能属于本局（上一局残骸）。
        //     `scan` 已经不再产出这种缓存（2026-11-24），这条是给「旧缓存 / 手改过状态」兜底：
        //     立刻重扫，别拿着一张不知道是谁的表一直画下去。
        if c.scene_addr.is_none() && c.status_addr.is_none() && c.sd.is_none() && c.center_addr.is_none()
        {
            why("缓存里没有本局身份（上一局残留的排期表）");
            return Poll::Rescan;
        }

        // ① 指针链优先（ADR-0054）：根对象还在就直接把这一局读出来（一拍十几个点读，不扫堆）。
        //    根对象没了 = 换局 / 退出对局 —— 这是**最便宜也最可靠**的换局信号。
        let chain = match c.sd {
            Some(sd) => {
                if w::rd_u64(h, sd) != Some(c.sd_class) {
                    // **根对象被客户端重建了**（每回合 / 换阶段都会重建一次，实测整包重扫平均
                    // 4.3 s、最慢 20 s，这一段就是「每回合都在重扫」的来源）。先就地重定位：
                    // 只在旧地址附近的堆段里找指向 `SceneGameData` 的槽，通常几百毫秒。
                    let t0 = std::time::Instant::now();
                    match c.scene_addr.and_then(|sv| relocate_root(h, sd, sv)) {
                        Some(new_sd) => {
                            c.sd = Some(new_sd);
                            crate::log_line(
                                app,
                                &format!(
                                    "根对象换地址 → 就地重定位（{} ms，0x{sd:X} → 0x{new_sd:X}）",
                                    t0.elapsed().as_millis()
                                ),
                            );
                            read_chain(h, new_sd)
                        }
                        None => {
                            why("对局根对象没了（换局）");
                            return Poll::Rescan;
                        }
                    }
                } else {
                    read_chain(h, sd)
                }
            }
            None => None,
        };

        // 走到这里只剩「没有根对象」的旧缓存：仍按对象头校验（状态 / 场景 / 排期表）。
        if chain.is_none() {
            if let Some(a) = c.status_addr {
                if w::rd_u64(h, a) != Some(c.status_class) {
                    why("战场状态对象没了");
                    return Poll::Rescan;
                }
            }
            if let Some(a) = c.scene_addr {
                if w::rd_u64(h, a) != Some(c.scene_class) {
                    why("场景对象没了");
                    return Poll::Rescan;
                }
            }
            // 进对局前只有 `AutoChessDataCenter`：它被换掉（换局 / 回大厅）就重扫
            if let Some(a) = c.center_addr {
                if w::rd_u64(h, a) != Some(c.center_class) {
                    why("本局信息对象没了");
                    return Poll::Rescan;
                }
            }
        }

        let chain_status = match &chain {
            Some(ch) => Some(LiveStatus {
                state: ch.state,
                round: ch.round,
                force_end: ch.force_end,
                players: ch.players.clone(),
                escaped: ch.escaped,
                self_total: 0,
                self_killed: 0,
                self_escaped: 0,
                kills: 0,
                enemy_escaped: 0,
                enemy_encountered: 0,
                addr: match c.sd {
                    Some(sd) => format!("0x{sd:X}"),
                    None => String::new(),
                },
                chain: true,
                boss_damage: Vec::new(),
                boss_total: 0,
                boss_hp: 0,
                boss_hp_ratio: -1.0,
                boss_hits: Vec::new(),
                boss_players: Vec::new(),
                battle_pairs: Vec::new(),
                char_output: Vec::new(),
                char_output_round: 0,
                battle_secs: 0.0,
                game_secs: 0.0,
                view_index: 0,
            }),
            None => None,
        };
        // 链上读不到玩家（`RunTimeScenePlayerData` 的字典布局随客户端变）→ 退回服务端那份状态对象：
        // HP / 漏怪 / 自战都在它身上，正确性优先（2026-11-25 实机：链上 players 为空、记录里的血是错误的）。
        let mut status = match chain_status {
            Some(mut st) if st.players.is_empty() => {
                match c.status_addr.and_then(|a| read_status(h, a)) {
                    Some(live) => {
                        st.players = live.players;
                        st.escaped = live.escaped;
                        Some(st)
                    }
                    None => Some(st),
                }
            }
            other => other,
        };
        // 链上没有根对象（还没建出来 / 读失败）→ 退回服务端那份状态：本局当前回合的权威出怪也在它身上
        if status.is_none() {
            status = c.status_addr.and_then(|a| read_status(h, a));
        }
        // **服务端算的「每人对领袖伤害」**（`AutoChessBattlePlayerRuntimeInfo.bossDamage@0x34`）
        // 只在服务端那份状态对象上有，客户端链上那份没有 —— 这里按 uid 补一次（ADR-0204 §16）。
        if let (Some(st), Some(a)) = (status.as_mut(), c.status_addr) {
            if let Some(srv) = read_status(h, a) {
                for p in st.players.iter_mut() {
                    if let Some(q) = srv.players.iter().find(|q| q.uid == p.uid) {
                        p.boss_damage = q.boss_damage;
                    }
                }
            }
        }
        // **上一局的结算对象还活着**（ADR-0072）：`state=7 round=15` 类指针全对，但它不是本局的。
        // 不采用 —— 本局状态对象一般几秒内就建出来；这中间看板宁可写「—」。
        if let Some(st) = &status {
            if status_before_match(st.state, st.force_end, now_secs(), MATCH_START_AT.load(Ordering::SeqCst)) {
                status = None;
            }
        }
        // 这一拍的阶段：循环尾的「结算轻探」要用，而 `status` 下面会被 move 进快照（ADR-0174）
        let poll_state = status.as_ref().map(|s| s.state);
        // 这一拍用的 DataCenter（含「缓存缺失时沿用上一份」的兜底）—— 记录本吸收联防数据时复用。
        let mut center_now_saved: Option<usize> = None;
        // **首领回合的干员输出**（ADR-0116）：`AutoChessDataCenter.battleStatus.bossDamageList`
        // 只在领袖战里非空（`ClearBossDamageList` 会在换回合时清表），所以这里每拍顺手读一次 ——
        // 几个点读，和 `battleStatus` 同一个模型，不额外扫堆。
        if let Some(st) = status.as_mut() {
            // 本局 seed（沿用 / 按住都拿它当「是不是同一局」的判据；0 = 这一拍读不到场景）
            let seed_now = c
                .scene_addr
                .and_then(|sa| read_scene(h, sa))
                .map(|sc| sc.stage_seed)
                .unwrap_or(0);
            // `center_addr` 这一拍可能因为换阶段重建 / 增量扫描没命中而丢（ADR-0123），
            // 那时沿用上一次那份 —— 只认「类名对得上 + 本局 seed 对得上」。
            let center_now = c.center_addr.or_else(|| {
                let (a, cls) = last_center_get()?;
                if seed_now == 0 || w::rd_u64(h, a) != Some(cls) {
                    return None;
                }
                (w::rd_i32(h, a + 0x98).unwrap_or(0) == seed_now).then_some(a)
            });
            if c.center_addr.is_none() && center_now.is_some() && warned_center_round != st.round {
                warned_center_round = st.round;
                crate::log_line(
                    app,
                    &format!(
                        "[center] R{} 扫描这一拍没给 DataCenter，沿用 0x{:X}（类名 / seed 都对得上）",
                        st.round,
                        center_now.unwrap_or(0)
                    ),
                );
            }
            if let Some(center) = center_now {
                center_now_saved = Some(center);
                if let Some((rows, hp)) = read_boss_damage(h, center) {
                    st.boss_total = rows.iter().map(|r| r.damage).sum();
                    // `bossHp` 是**当前剩余**（只减不增）：面板的百分比分母是**总生命**，
                    // 所以这里取本局本回合见到的最大值（`boss_hp_ceiling`）。
                    // **只在列表非空时更新**：列表只在首领战里维护，空表的那些拍（备战 / 换回合）
                    // 读到的 `bossHp` 可能是上一场的残留。
                    if !rows.is_empty() {
                        st.boss_hp = boss_hp_ceiling(center, st.round, hp);
                        st.boss_hp_ratio = boss_hp_ratio_of(h, center);
                    }
                    st.boss_players = read_boss_players(h, center, st.boss_hp);
                    st.boss_damage = rows;
                }
                // 上行那份「每棋子对领袖伤害」（ADR-0204 §9）：与榜单前三互补，而且**不截断**；
                // 取的时候顺便按 `(seed, round)` 归并。非首领回合这里恒空。
                // **领袖倒了之后不再累加**（ADR-0204 §14）：那几秒客户端还在上报，服务端不记。
                let dead = boss_died(seed_now, st.round, st.boss_hp_ratio);
                st.boss_hits = drain_boss_hits(seed_now, st.round, dead);
                // 上行那份的汇总行（ADR-0204 §9）：**放在 state 判断之外**，否则结算那一拍
                // （state=7）不写，`[bosshist]` 也永远不会触发。
                let self_idx_all = w::rd_i32(h, center + 0x38).unwrap_or(0);
                log_boss_hits(app, st.round, st.state, self_idx_all, &st.boss_hits);
                // 实验线（ADR-0116 §6）：**不能挂在 `bossDamageList` 下面** —— 那张表只在首领战里
                // 有内容，普通回合读不到它的时候整段探针都不会跑（2026-12-07 06:1x~06:2x 的教训）。
                //   ① `BattleStats.charAdvancedStats`：每名干员打**所有敌人**的总输出；
                //   ② `BattleVerboseRecorder.m_detailLogs`：逐事件的 source / target / realDelta
                //      （能按目标聚合「对首领」）。注意不是 `m_logs`，那是玩家操作流水。
                if matches!(st.state, 4 | 5 | 6 | 100 | 104) {
                    // **正在看队友就别读输出表**（ADR-0123 §3.7）：视角切过去时客户端会把
                    // 他那一场的统计改进我们这条 `BattleStats`，那些行既不是我的、也不是联防，
                    // 读进来就是污染。这一拍按「空」处理 —— 于是沿用同一回合上一份（我自己的）。
                    let self_idx = w::rd_i32(h, center + 0x38).unwrap_or(0);
                    let view_idx = view_player_index(h, center);
                    st.view_index = view_idx;
                    // 实况输出卡的 DPS 分母：真实钟 + 游戏钟（ADR-0162 / 0163）
                    let (real_secs, game_secs) = battle_clock_of(h, center)
                        .map(|(bc, t)| (t, battle_game_secs(h, bc).unwrap_or(0.0)))
                        .unwrap_or((0.0, 0.0));
                    st.battle_secs = real_secs;
                    st.game_secs = game_secs;
                    let spectating = spectating_now(self_idx, view_idx);
                    log_spectate(app, st.round, spectating, self_idx, view_idx);
                    // 看队友时把字典**每一条**都摊开写一行（ADR-0127）：要弄清客户端到底是
                    // 「把我们这条改成他的」还是「把键重新编号」，只能逐条对。
                    if spectating {
                        log_status_entries(app, st.round, view_idx, &char_source_entries(h, center));
                    }
                    let mut outs = if spectating {
                        Vec::new()
                    } else {
                        read_char_output(h, center)
                    };
                    if outs.is_empty() {
                        // 这一拍空（看队友 / 重建字典 / 刚重扫完）→ 沿用**同一局同一回合**上一份
                        let g = LAST_CHAR_OUTPUT.lock().unwrap_or_else(|e| e.into_inner());
                        if seed_now != 0 && g.0 == seed_now && g.1 == st.round {
                            outs = g.2.clone();
                        }
                    } else {
                        let mut g = LAST_CHAR_OUTPUT.lock().unwrap_or_else(|e| e.into_inner());
                        *g = (seed_now, st.round, outs.clone());
                    }
                    log_char_output(app, st.round, &outs);
                    // 首领战里再摊两份原件（ADR-0203）：整张表（含还没并的 `token_*` / `trap_*`）
                    // 与「表合计 vs 榜单我这几行」。前者回答「召唤物有多少、有没有认不出的」，
                    // 后者回答「这张表到底比游戏榜单少多少」。看队友那几拍不写（表是他那场的）。
                    if !spectating && !st.boss_damage.is_empty() {
                        log_char_raw(app, st.round, h, center);
                        log_output_gap(
                            app,
                            st.round,
                            st.state,
                            self_idx,
                            &outs,
                            &st.boss_damage,
                        );
                    }
                    log_char_advanced(app, st.round, h, center);
                    // 击杀 / 漏怪：`BattleStats.enemyStats`（ADR-0130）
                    if let Some(lg) = battle_logger(h, center) {
                        if let Some(r) = read_enemy_counters(h, lg) {
                            st.kills = r.0;
                            st.enemy_escaped = r.1;
                            st.enemy_encountered = r.2;
                            let stats = w::rd_u64(h, lg + 0x30).unwrap_or(0) as usize;
                            let killed_cnt =
                                w::rd_i32(h, stats + 0x10).unwrap_or(-1);
                            let total_dmg = rd_f32(h, stats + 0xBC).unwrap_or(f32::NAN);
                            let st_addr = self_battle_status(h, center).map(|(a, _)| a).unwrap_or(0);
                            log_enemy_counters(
                                app,
                                st.round,
                                h,
                                st_addr,
                                killed_cnt,
                                total_dmg,
                                &r,
                                (st.self_total, st.self_killed, st.self_escaped),
                                matches!(st.state, 5 | 6 | 7),
                            );
                        }
                    }
                    st.char_output = outs;
                    st.char_output_round = st.round;
                    let (n, sample) = read_detail_tail(h, center, 4);
                    log_log_tail(app, st.round, n, &sample);
                    let mut bc_diag = battle_logger_diag(h, center);
                    if let Some((bc, _)) = battle_clock_of(h, center) {
                        let g = battle_game_secs(h, bc)
                            .map(|v| format!("{v:.1}s"))
                            .unwrap_or_else(|| "—".into());
                        bc_diag.push_str(&format!(
                            " speed={} game={g}",
                            battle_speed_level(h, bc)
                        ));
                    }
                    log_bc_diag(app, st.round, &bc_diag);
                    st.battle_pairs = poll_log_pairs(h, center);
                    log_log_agg(app, st.round, &st.battle_pairs);
                } else {
                    st.battle_pairs.clear();
                    // 备战 / 结算**不清空**：继续显示上一场那份（带回合号），否则选悬赏那种长备战
                    // 里输出卡整块消失，看起来就像「这一回合没有输出」。
                    let g = LAST_CHAR_OUTPUT.lock().unwrap_or_else(|e| e.into_inner());
                    if seed_now != 0 && g.0 == seed_now && !g.2.is_empty() {
                        st.char_output = g.2.clone();
                        st.char_output_round = g.1;
                    } else {
                        st.char_output.clear();
                        st.char_output_round = 0;
                    }
                }
                log_match_probe(app, st.round, &match_probe(h, center));
                // 联防逐杀探针（ADR-0217）：只写日志，给「谁帮谁兜了多少」先实机验证取数。
                probe_help_kills(app, h, center, st.round, st.state);
            }
        }
        // 相机档位由独立线程读（ADR-0082），这里不再触发探针


        // ①-1b **服务端状态对象一直没扫到**：
        //     阶段 / 回合 / 权威出怪 / 层数都在服务端那份 `AutoChessBattleSceneStatus` 上，
        //     没有它整块看板就停在「扫描中」，后面所有回合都读不到（2026-12-06 23:41 那局整整 48 分钟）。
        //     只有链上根对象时（`status` 可能也为 None）同样要重扫：扫描可能收下的是**开战前那一份**
        //     空壳根对象，真对象后来才建出来 —— 只看「有没有链上状态」就永远等不到重扫。
        //     判据：服务端状态地址缺 + 游戏还活着；4 拍（约 2 s）后重扫，20 s 节流。
        if c.status_addr.is_none() {
            no_server_status_ticks = no_server_status_ticks.saturating_add(1);
            if no_server_status_ticks >= NO_SERVER_STATUS_TICKS
                && crate::netsniff::game_alive_within(30)
            {
                let now = now_secs();
                let last = LAST_NO_STATUS_RESCAN.load(Ordering::SeqCst);
                if now > last && now - last > NO_SERVER_STATUS_GAP_SECS {
                    LAST_NO_STATUS_RESCAN.store(now, Ordering::SeqCst);
                    why("对局还在但没扫到服务端状态（层数 / 权威出怪读不到）");
                    return Poll::Rescan;
                }
            }
        } else {
            no_server_status_ticks = 0;
        }

        // ①-1 **对局还活着、却一直读不到状态** = 手上这份缓存是上一局的
        //     （典型：扫到的 `AutoChessDataCenter` 滞后一局，却因为「算身份」让 ①-0 不触发）。
        //     2026-11-28 17:25 实机就是：`state=None` 持续 6 分钟、排期只剩正在回收的残留行。
        //     判据用**外核心跳**（采集端 `lastGameAt`）：大厅里手动开扫没有心跳，不会误触发。
        if status.is_none() {
            no_status_ticks = no_status_ticks.saturating_add(1);
            if no_status_ticks >= NO_STATUS_RESCAN_TICKS && crate::netsniff::game_alive_within(30) {
                let now = now_secs();
                let last = LAST_NO_STATUS_RESCAN.load(Ordering::SeqCst);
                if now > last && now - last > NO_STATUS_RESCAN_GAP_SECS {
                    LAST_NO_STATUS_RESCAN.store(now, Ordering::SeqCst);
                    why("对局还在（心跳正常）但连续 15 s 读不到状态（多半是上一局的 DataCenter）");
                    return Poll::Rescan;
                }
            }
        } else {
            no_status_ticks = 0;
        }
        // 自战计数（ADR-0048）：**优先走 DataCenter 的指针链**（`battleStatus@0xF0` →
        // `m_selfBattleStatusInfo@0x20`，ADR-0123），那条链只要 DataCenter 是本局的就在；扫堆那条（`self_addr`）作兜底。
        // 「是本局的」判据 = `DataCenter.stageRandomSeed@0x98` 与本局场景的 seed 相同 ——
        // 大厅里 DataCenter 会滞后一局，光看「对象在」会把上一局的自战数当成这一局的。
        let center_seed_ok = match (c.center_addr, c.scene_addr.and_then(|a| read_scene(h, a))) {
            (Some(a), Some(sc)) => w::rd_i32(h, a + 0x98).unwrap_or(0) == sc.stage_seed,
            _ => false,
        };
        // 本局战场（2026-11-25）：读 DataCenter 那条链上的 `LevelData.levelId` —— 服务端给的关卡数据，
        // 一读就有、确定。读不到就留空，HUD 退回「本局页识别」或写「—」（不猜）。
        //
        // 「这份 DataCenter 属不属于本局」判两档：有场景 → seed 必须相同；**还没有场景**
        // （确认本局信息 / 选策略那一屏，ADR-0055）→ 只认 `forceEndTime == 0`。
        // 这样那一屏也能直接看到战场，不用等到进对局。
        let center_belongs = match (c.center_addr, c.scene_addr.and_then(|a| read_scene(h, a))) {
            (Some(a), Some(sc)) => w::rd_i32(h, a + 0x98).unwrap_or(0) == sc.stage_seed,
            (Some(a), None) => center_fresh(h, a),
            _ => false,
        };
        if center_belongs {
            if let Some(a) = c.center_addr {
                if let Some((level_id, map_id)) = read_battle_level(h, a) {
                    if let Some(bf) = battlefield_of_ids(&level_id, &map_id) {
                        // 只有真的变了才推一次（这条不在 `sig` 里，得自己 publish，
                        // 否则「战场」要等到别的字段变化才上屏）
                        let changed = with_state(|s| {
                            if s.battlefield.as_deref() == Some(bf.as_str()) {
                                false
                            } else {
                                s.battlefield = Some(bf);
                                true
                            }
                        });
                        if changed {
                            publish(app);
                        }
                    }
                }
            }
        }
        let chain_self = if center_seed_ok {
            c.center_addr.and_then(|a| read_self_chain(h, a))
        } else {
            None
        };
        if let Some(st) = status.as_mut() {
            match chain_self {
                Some((total, killed, escaped)) => {
                    st.self_total = total;
                    st.self_killed = killed;
                    st.self_escaped = escaped;
                }
                None => {
                    if let Some(a) = c.self_addr {
                        if let Some((total, killed, escaped)) = read_self(h, a) {
                            st.self_total = total;
                            st.self_killed = killed;
                            st.self_escaped = escaped;
                        }
                    }
                }
            }
        }
        // ---- 出怪排期（ADR-0208）----
        // 只有两个来源：
        //   · **整局表** = `AutoChessBattleSceneLoadingReadyUp.roundEnemies`（15 回合，冷启动读一次）；
        //   · **当前回合权威行** = 服务端 `AutoChessBattleSceneStatus.roundEnemies@0x30`，
        //     状态对象不在就退链上 `SceneRoundEnemyData.roundEnemies`（同一份数据的客户端副本）。
        // 当前回合权威行用来校验整局表属于本局，并在之后纠正当前回合。旧扫堆表 / 只补不删累计已删。
        let cur_round = status.as_ref().map(|s| s.round).unwrap_or(0);
        // **回合只许往前走**（用户 2026-11-30：「回合计数经常错」）。
        //
        // 同一局里 `round` 单调不减；读到倒退 = 抓到了上一局 / 上一份快照（旧对象还活着，
        // 类指针校验也能过）。这种拍**整个丢掉重扫**，既不让界面闪回旧回合，也不让记录本
        // 因为「回合倒退」把自己清空（那一清就是整局记录没了）。
        // 只在「确实在对局中」的阶段判，结算 / 结束那几拍允许回落。
        if cur_round > 0 && last_round > 0 && cur_round < last_round {
            let in_match_state = matches!(status.as_ref().map(|s| s.state), Some(2..=6) | Some(100..=104));
            if in_match_state {
                why(&format!("回合倒退（读到 R{cur_round}，刚才 R{last_round}）"));
                return Poll::Rescan;
            }
        }
        if cur_round > 0 {
            last_round = cur_round;
        }
        // **服务端那份批次按行自己的 `round` 归位**（ADR-0090）：只有「本回合」那些行算权威，
        // 别的回合的行（换回合前客户端先把下一回合填进来）一行都不能碰当前回合。
        //
        // 2026-12-05 实机：R14 结束那一拍 `status.round` 还是 14，`roundEnemies` 已经是 R15 的
        // `深池侦察犬×30 / 假想敌：丛生×6`。早先整批挂到 `cur_round`，
        // R14 的类型当场从 FLY 翻成 REFLECTION —— 回合计数变成「飞行 2/3、折射 4/3」。
        let status_rounds = c
            .status_addr
            .map(|a| read_status_round_enemies(h, a))
            .unwrap_or_default();
        let mut auth: Vec<LiveRound> = auth_rows_of_round(&status_rounds, cur_round);
        if (1..=15).contains(&cur_round) {
            log_foreign_status_rounds(app, cur_round, &status_rounds);
        }
        if auth.is_empty() {
            if let Some(ch) = &chain {
                if let Some(rows) = ch.rounds.get(&(cur_round.max(0) as u32)) {
                    auth = rows.clone();
                }
            }
        }


        // 悬赏 / 自战排期（ADR-0048 §9）：本回合**真的要出哪几只**。
        // 从服务端那份 `selfBattleInfo` 读（带 `instIdList`，已经合并好排期 + 悬赏），
        // 读不到就退链上 `SelfBattleData`；两边都没有 → `None`，前端退回档位表。
        // 自己那条 `preparationStatus` 靠 `selfIndex` 挑（场景每拍也读，这里先按场景那份取）
        let self_index = c
            .scene_addr
            .and_then(|a| read_scene(h, a))
            .map(|s| s.self_index)
            .unwrap_or(0);
        let bounty_t0 = std::time::Instant::now();
        let bounty = bounty_settled(read_bounty(h, c.status_addr, c.sd, self_index));
        let bounty_ms = bounty_t0.elapsed().as_millis() as u64;
        if bounty_ms >= 300 {
            // 慢到影响轮询就写一行（2026-12-01 20:0x 那局卡在 R3，就是这一坨解析太重）
            static SLOW_AT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let now = now_ms();
            let prev = SLOW_AT.load(Ordering::Relaxed);
            if now.saturating_sub(prev) >= 5000 {
                SLOW_AT.store(now, Ordering::Relaxed);
                crate::log_line(
                    app,
                    &format!(
                        "[perf] 悬赏/应出 解析 {bounty_ms} ms（R{} state={}），轮询可能被拖慢",
                        status.as_ref().map(|s| s.round).unwrap_or(0),
                        status.as_ref().map(|s| s.state).unwrap_or(-1)
                    ),
                );
            }
        }
        // 盟约层数探针（ADR-0047 §3.3）：真层数以服务端 prep 条目里的 `stackCnt` 为准；
        // 客户端 `GarrisonBond` 在 11-24 构建里也带层数（0x20/0x24/0x28），但那是镜像、
        // 可能滞后，这里不混用（兜底方案见 ADR-0151 §3）。每拍顺手记一条。
        if let Some(a) = c.status_addr {
            let want_rescan = capture_prep_bonds(
                app,
                h,
                a,
                status.as_ref().map(|s| s.round).unwrap_or(0),
                status.as_ref().map(|s| s.state).unwrap_or(-1),
                c.scene_addr.map(|x| x as u64).unwrap_or(0),
            );
            if want_rescan {
                // 层数整张全 0 = 状态对象很可能挑到了不带载荷的那份副本：丢掉它重扫
                why(&format!("盟约层数整张全 0（状态对象 0x{a:X}）"));
                return Poll::Rescan;
            }
        }
        // **临时诊断**（2026-11-27）：悬赏档的备战阶段把状态对象上那几格的原始字段摊进 app.log
        // —— **进备战那一拍**（`state=2`，还没选）和**选完之后**（`state=3`）各摊一次。
        // 只有后者能看出「谁选了哪张卡」（`effectEnemies` 里才是真的归属），也只有它能验
        // 「先显示成别的卡、后来自愈」到底读到了什么。每局每个回合每个阶段只摊一次，不刷屏。
        if let Some(a) = c.status_addr {
            let st = status.as_ref().map(|s| s.state).unwrap_or(-1);
            let r = status.as_ref().map(|s| s.round).unwrap_or(0);
            let phase = match st {
                2 => 2,
                3 => 3,
                _ => 0,
            };
            if phase != 0 && matches!(r, 3 | 4 | 9 | 11) {
                static DUMPED: std::sync::Mutex<Option<(usize, i32, i32)>> =
                    std::sync::Mutex::new(None);
                let mut g = DUMPED.lock().unwrap_or_else(|e| e.into_inner());
                if *g != Some((a, r, phase)) {
                    *g = Some((a, r, phase));
                    drop(g);
                    let text = bounty_raw_dump(h, a, r, st);
                    crate::log_line(app, &text);
                }
            }
        }

        // 场景数据每拍也读：准备阶段只有它（禁用盟约 / 首领），进作战后它仍然是最便宜的那份。
        // 链上有就从链上取（同一份 module，地址随对局走，不会停在上一局）。
        let scene = match &chain {
            Some(ch) if ch.scene.is_some() => ch.scene.clone(),
            _ => c
                .scene_addr
                .and_then(|a| read_scene(h, a))
                // 进对局前没有 `SceneGameData`：本局信息在 `AutoChessDataCenter` 里（ADR-0055）
                .or_else(|| {
                    // 大厅里那个 `AutoChessDataCenter` 还带着上一局的首领 / 禁用盟约 ——
                    // 它的 `forceEndTime` 已经过去了，就别再当本局信息画（ADR-0055）
                    c.center_addr
                        .filter(|a| center_fresh(h, *a))
                        .and_then(|a| read_center_scene(h, a))
                }),
        };

        // ④ 对局记录（ADR-0047）：4 位玩家的布阵 / 盟约人数 + 这一拍的漏怪明细。
        //    每拍读（4 人 × 十几个点读，远便宜于扫堆），按回合攒进记录本 —— 记录本放在
        //    全局，收起 HUD / 重扫堆都不会丢历史；**换局**（身份变了）才清空。
        let (records, session) = {
            // 布阵：**优先走字典**（键 = 玩家序号，实机确认可靠）；形状扫只当兜底
            let live_dict = chain.as_ref().and_then(|c| c.runtime_dict).or(c.runtime_dict);
            let mut boards = match live_dict {
                Some(d) => {
                    let rows = read_players_from_dict(h, d);
                    if rows.is_empty() {
                        // ⚠️ 这里**不能**直接 Rescan（2026-11-24 17:36 实测：那样每拍都重扫，
                        // 变成「扫 6.2 s → 立刻再扫」的死循环，publish 永远轮不到）。
                        // 换局与否由对象头判（`cache_valid` 核 `runtime_dict_class`）；
                        // 这里只当「这一拍还没读到布阵」，连续 20 拍（10 s）才重扫一次。
                        dict_empty = dict_empty.saturating_add(1);
                        Vec::new()
                    } else {
                        dict_empty = 0;
                        rows
                    }
                }
                None => read_runtime_boards(h, &c.runtime_players),
            };
            // 生命以**服务端那一拍**为准（`AutoChessBattleSceneStatus.runtimePlayers`，ADR-0043 已验证）；
            // 字典值对象里的 `+0x14` 在作战阶段会读到 0，不能当生命用。
            if let Some(st) = status.as_ref() {
                for b in boards.iter_mut() {
                    if let Some(p) = st.players.iter().find(|p| p.uid == b.index) {
                        b.hp = p.hp;
                    }
                }
            }
            // 玩家集合变化（有人退 / 重连）：写一行 —— 「某张卡后面回合空了」时能直接看出是谁、
            // 哪一回合没的（2026-12-01 那局 uid 4 从 R1 起就没有 runtime 数据，光看落盘分不出）。
            {
                static LAST_INDICES: Mutex<Option<Vec<i32>>> = Mutex::new(None);
                let mut now_idx: Vec<i32> = boards.iter().map(|b| b.index).collect();
                now_idx.sort_unstable();
                now_idx.dedup();
                let mut g = LAST_INDICES.lock().unwrap_or_else(|e| e.into_inner());
                if g.as_ref() != Some(&now_idx) {
                    if let Some(prev) = g.as_ref() {
                        crate::log_line(
                            app,
                            &format!(
                                "[records] 玩家集合变化：{prev:?} → {now_idx:?}（有人退 / 重连？）"
                            ),
                        );
                    }
                    *g = Some(now_idx);
                }
            }
            // **掉线 / 重连**：`connectStateType` 翻转时写一行，并且**每次原始值变化都摊一遍**。
            //
            // 为什么要摊原始值：现在「离线」的判据是 `connectStateType == 1` 算在线（dump 的枚举
            // 注释），但**掉线时它到底翻成几（0 / 2 / 别的）实机还没核过**。下一局直接看这一行：
            // `[records] connect @R9：P1=1 P2=0 P3=1 P4=-1`（`-1` = 这一拍没读到）。
            {
                static LAST_CONNECT: Mutex<Option<Vec<(i32, i32)>>> = Mutex::new(None);
                let mut now_state: Vec<(i32, i32)> =
                    boards.iter().map(|b| (b.index, b.connect_raw)).collect();
                now_state.sort_unstable();
                let r = status.as_ref().map(|s| s.round).unwrap_or(0);
                let mut g = LAST_CONNECT.lock().unwrap_or_else(|e| e.into_inner());
                if g.as_ref() != Some(&now_state) {
                    let line: Vec<String> = now_state
                        .iter()
                        .map(|(uid, raw)| {
                            let online = boards
                                .iter()
                                .find(|b| b.index == *uid)
                                .and_then(|b| b.connect);
                            format!("P{uid}={raw}{}", if online == Some(true) { "" } else { "（离线）" })
                        })
                        .collect();
                    crate::log_line(
                        app,
                        &format!("[records] connect @R{r}：{}", line.join(" ")),
                    );
                    *g = Some(now_state);
                }
            }
            // 漏怪明细：**两份都读、合在一起**。
            //
            // · 服务端那份（`status+0x58`）有归属 / 敌人 id / 召唤物标记，但**要先扫到状态对象**；
            // · 客户端那份（链上 `sd+0x50` → `HelpBattleData.escapedEnemyInfos`）元素同构、一直在，
            //   2026-11-30 00:08 那局 `status=false` 挂了十几分钟，只靠服务端那份整局只记到 5 只。
            //
            // 两边是同一只怪时 `inst` 相同，记录本按 `(归属, inst, 召唤, 敌人)` 去重 → 不会重复。
            let cur_round = status.as_ref().map(|s| s.round).unwrap_or(0);
            // 每回合摊一次盟约原始字节（找真层数用；同回合再来直接返回）
            dump_bonds_raw(app, h, c, status.as_ref(), cur_round);
            // 回合结算那几支对象：每回合 / 内容一变写一行（找「每人漏了几只」，见函数注释）
            dump_settle_probe(app, h, c, cur_round);
            // `SelfBattleData` 的 `ListDict`2`（每回合每人一个数，见函数注释）
            dump_self_dict(app, h, c, status.as_ref(), cur_round);
            // 这一局的「身份」**只用场景对象**地址：它整局唯一且不随阶段重建。
            //
            // ⚠️ 以前是 `c.scene_addr.or(c.status_addr)`（没有场景对象就拿状态对象顶替），
            // 2026-11-27 实机踩到：R15 首领战那几拍 `scene=false`（对象没了、状态对象还在），
            // 身份从「场景地址」翻成「状态地址」→ 记录本当这一局是**新的一局**整本清掉 →
            // 结算落盘出来的是空记录（`stageSeed=0`、`startedAt=R15`、4 人全空、
            // 文件名 `match-…-0-0.json`）。所以缺场景对象时**宁可没有身份**（`None`），
            // 让记录本沿用上一拍那条 —— 有没有换局由 seed / 强身份判（见 `record_book`）。
            let key = c.scene_addr.map(|a| a as u64);
            // 记录本按「(地址, stageSeed)」认局：新一局可能复用上一局的地址（见 `RecBook.seed`）
            let book_seed = scene.as_ref().map(|s| s.stage_seed).unwrap_or(0);
            // 游戏自己的战斗时钟（ADR-0162 / 0163）：`(BattleController, 真实秒, 游戏秒)` 每拍读一次；
            // 换场时旧钟还会多活几拍，所以按地址分段，不能取全局最大。
            let battle_clock = c.center_addr.and_then(|a| {
                let (bc, t) = battle_clock_of(h, a)?;
                Some((bc, t, battle_game_secs(h, bc)))
            });
            let mut guard = record_book(key, book_seed);
            let book = match guard.as_mut() {
                Some(b) => {
                    // **联防逐杀 / 再漏**（ADR-0218）：在下面的 `leaks` 处理前先吸收，
                    // 让 `369` 能归到最近一场联防的回合（`last_help_round`）。
                    if let (Some(st), Some(center)) = (status.as_ref(), center_now_saved) {
                        b.absorb_help(h, center, st.round, st.state);
                    }
                    // 本局基线：第一次进 poll 时把「赛季 → 总奖杯」拍一张；结算后再拍一张，差值就是本局获得。
                    if let Some(stt) = status.as_ref() {
                        let started = b.absorb_phase(stt.round, stt.state, battle_clock);
                        // 诊断：新的一段写一行（含 BattleController 地址），换场那几拍一眼能看出来
                        if started {
                            if let Some((bc, t, g)) = battle_clock {
                                let sp = battle_speed_level(h, bc);
                                let gs = g
                                    .map(|v| format!("{v:.2}s"))
                                    .unwrap_or_else(|| "—".into());
                                crate::log_line(
                                    app,
                                    &format!(
                                        "[battle] R{} 新战斗 bc=0x{bc:X} 倍速档 {sp} 游戏钟 {gs} 实时钟 {t:.2}s",
                                        stt.round
                                    ),
                                );
                            }
                        }
                        if matches!(stt.state, 7 | 8 | 9) && b.battle_done.insert(stt.round) {
                            if let Some((bc, t, g)) = battle_clock {
                                let sp = battle_speed_level(h, bc);
                                let gs = g
                                    .map(|v| format!("{v:.2}s"))
                                    .unwrap_or_else(|| "—".into());
                                let ratio = match g {
                                    Some(g) if t > 0.5 => format!("{:.2}x", g / t),
                                    _ => "—".into(),
                                };
                                crate::log_line(
                                    app,
                                    &format!(
                                        "[battle] R{} 结束 倍速档 {sp} 游戏钟 {gs} 实时钟 {t:.2}s 实测倍率 {ratio}",
                                        stt.round
                                    ),
                                );
                            }
                        }
                        // **这一局怎么结束的**（ADR-0174）：结算对象只在 `state=7` 那几拍存在
                        // （实机 0.3 s，靠 poll 尾部那段 100 ms 轻探才抓得住）。读到就记、只记一次；
                        // 落盘在同一个 tick 的后面，所以结果不会晚到。
                        if matches!(stt.state, 7 | 8 | 9) && b.settle.is_none() {
                            match read_settle_result(h, c.sd, c.status_addr, stt.round) {
                                Some(s) => {
                                    let bosses = if s.bosses.is_empty() {
                                        "没有首领记录".to_string()
                                    } else {
                                        s.bosses
                                            .iter()
                                            .map(|x| {
                                                format!(
                                                    "{} {}{}",
                                                    if x.boss_id.is_empty() { "?" } else { x.boss_id.as_str() },
                                                    if x.dead { "死" } else { "未死" },
                                                    if x.hidden { "/隐秘" } else { "/普通" }
                                                )
                                            })
                                            .collect::<Vec<_>>()
                                            .join("、")
                                    };
                                    crate::log_line(
                                        app,
                                        &format!(
                                            "[settle] R{} 结果 {}（settleState={:?}；{bosses}）",
                                            s.round, s.kind, s.state
                                        ),
                                    );
                                    b.settle = Some(s);
                                    // **由结算结论推断奖杯数**（ADR-0206）：奖杯探针定位不到 `PlayerData`
                                    // 时（2026-12-14 那批老记录）光靠差值拿不到数；难度在 `scene.modeId` 里
                                    // （结算那几拍 scene 常常已经没了 → 用 `last_scene` 那份）。
                                    let mode_id = scene
                                        .as_ref()
                                        .and_then(|s| s.mode_id.clone())
                                        .or_else(|| {
                                            b.last_scene.as_ref().and_then(|s| s.mode_id.clone())
                                        });
                                    if let (Some(st), Some(mode)) = (b.settle.as_ref(), mode_id.as_deref()) {
                                        b.trophy = crate::settlement::trophy_from_settle(
                                            &st.kind, st.round, mode,
                                        );
                                        if let Some(t) = b.trophy {
                                            crate::log_line(
                                                app,
                                                &format!(
                                                    "[trophy] R{} 由结算推断 +{t}（{} {}）",
                                                    st.round, st.kind, mode
                                                ),
                                            );
                                        }
                                    }
                                }
                                None => crate::log_line(
                                    app,
                                    &format!("[settle] R{} 没读到结算对象（结果这局空缺）", stt.round),
                                ),
                            }
                        }
                    }
                    if !c.static_players.is_empty() {
                        b.set_static(&c.static_players, h);
                    }
                    // **昵称 / 策略以抓包为准**（用户 2026-11-28）：`300.staticPlayers` 整局都在，
                    // 而内存那 4 份 `StaticScenePlayerData` 进对局后往往会消失 → 记录里昵称空、
                    // 策略时有时无。抓包这份覆盖内存那份（内存只当兜底）。
                    if let Some(ns) = crate::netsniff::snapshot() {
                        b.apply_net_players(&ns.players, status.as_ref().map(|s| s.round).unwrap_or(0));
                    }
                    // **「谁选了第几张」也以抓包为准**：`302.specialPreparation` 自带 `round`
                    // （这一屏出现在 R3 / R9 / R11），不必依赖「这一拍内存正好停在 `state=2`」
                    // —— 2026-11-28 23:13 那局只在 R3 记到（R9/R11 都被重扫错过），就是因为它。
                    if let Some(nb) = crate::netsniff::state().bounty {
                        if (1..=15).contains(&nb.round) && !nb.picks.is_empty() {
                            let picks: Vec<LiveSpPick> = nb
                                .picks
                                .iter()
                                .filter(|p| p.uid_index > 0 && p.choice >= 0)
                                .filter_map(|p| {
                                    // `choice` 是**槽位号**（`slotId`），不是候选列表下标
                                    let slot = nb.slots.iter().find(|s| s.slot_id == p.choice)?;
                                    Some(LiveSpPick {
                                        uid: p.uid_index,
                                        choice: p.choice,
                                        unit_id: Some(slot.unit_id.clone()),
                                        slot_id: p.choice,
                                    })
                                })
                                .collect();
                            b.absorb_sp_picks(nb.round, &picks, true);
                        }
                    }
                    // **结算 / 结束那几拍不记策略**：客户端在这几拍会重建 / 复用对象，
                    // `skillStatus.skillId` 可能指到别人的那条（2026-11-28 23:13 那局 P1
                    // 整局都是「复奏」，却在 R15 结算那一拍记成了「卡莱莎」）。
                    let in_match = matches!(status.as_ref().map(|s| s.state), Some(2..=6) | Some(100..=104));
                    // **召唤物名字表**（ADR-0153）：`inst >> 16` → 召唤者敌人 id。
                    // 进程内读一次（表是静态数据），读不到就是空表，下面两条路照旧「未识别」。
                    let summon_map = summon_id_map(h, c.pid, c.center_addr);
                    // 诊断：这张表第一次读到就写一行（带样本）——下一局对着日志就知道读没读对。
                    {
                        static LOGGED: std::sync::atomic::AtomicBool =
                            std::sync::atomic::AtomicBool::new(false);
                        if !summon_map.is_empty() && !LOGGED.swap(true, Ordering::Relaxed) {
                            let sample = summon_map
                                .iter()
                                .take(3)
                                .map(|(k, v)| format!("{k}={v}"))
                                .collect::<Vec<_>>()
                                .join(" ");
                            crate::log_line(
                                app,
                                &format!("[summon] 标识符表 {} 条：{sample}", summon_map.len()),
                            );
                        }
                    }
                    // ---- ① 自战漏怪（计数 + 明细）----
                    //
                    // 必须**先**吃：下面「漏怪明细」里客户端那份的召唤物条目没有敌人名字 /
                    // 也认不出归属，要靠这里刚记下的「自己漏掉的实例 id 集合」补归属。
                    //
                    // · 计数：抓包 `337 SelfBattleEnemyEscapeUp` 每漏一只发一条（跟有没有联防无关；
                    //   内存里 `SelfBattleRoundStatus` 这一版读不到，恒 0/0/0）。
                    // · 明细：`337` 正文是 `[u32 BE enemyInstId][u8 isToken]`，用同一回合「应出」的
                    //   `instIdList` 反查就是敌人 id（`bounty.inst_enemy`，服务端那份不在时由链上
                    //   `SelfBattleData` 补）。
                    //
                    // 采集端把每条漏怪正文写进 `leaks.jsonl`（每条立刻写盘）。文件不存在 / 还是空的
                    // （老采集端）就退回 `stats.json` 的计数增量 —— 只有数量，至少不丢。
                    {
                        let empty_inst: BTreeMap<i32, String> = BTreeMap::new();
                        let inst_enemy = bounty
                            .as_ref()
                            .map(|b| &b.inst_enemy)
                            .filter(|m| !m.is_empty())
                            .unwrap_or(&empty_inst);
                        let filled = b.resolve_self_escapes(inst_enemy);
                        if filled > 0 {
                            crate::log_line(
                                app,
                                &format!("[leaks] 自战漏怪反查补上 {filled} 只的敌人 id"),
                            );
                        }
                        let events = crate::netsniff::leaks_raw();
                        let has_wire = !events.is_empty();
                        if has_wire {
                            let cutoff = LEAK_CUTOFF_MS.load(Ordering::Relaxed);
                            for ev in &events {
                                if ev.id != 337 || ev.ms < cutoff {
                                    continue;
                                }
                                // 回合还没读到（0）时**不消费**这条：下一拍读到回合再记，
                                // 免得「本局第一条自战漏怪被算到 R0」而丢掉。
                                if !(1..=15).contains(&cur_round) {
                                    continue;
                                }
                                {
                                    let mut seen =
                                        seen_leaks().lock().unwrap_or_else(|e| e.into_inner());
                                    if !seen.insert((ev.ms, ev.hex.clone())) {
                                        continue;
                                    }
                                }
                                // 正文解不出来也照样记一条（数量不能丢），只是没有敌人 id
                                let (inst, mut enemy, mut token) = match parse_337(&ev.hex) {
                                    Some(w) => {
                                        let (i, e) = pick_self_inst(&w.inst_candidates, inst_enemy)
                                            .unwrap_or((0, String::new()));
                                        (i, e, w.token)
                                    }
                                    None => (0, String::new(), false),
                                };
                                // 召唤物：`337` 只带实例号，名字按高 16 位的标识符查表（ADR-0153）
                                if enemy.is_empty() {
                                    if let Some(n) = summon_name(&summon_map, inst) {
                                        enemy = n;
                                        token = true;
                                    }
                                }
                                let key = if inst > 0 { inst as i64 } else { -(ev.ms as i64) };
                                let esc = RecSelfEscape { enemy: enemy.clone(), inst, token };
                                if b.note_self_escape(cur_round, key, esc) {
                                    crate::log_line(
                                        app,
                                        &format!(
                                            "[leaks] 自己 R{cur_round} 漏 {} inst={inst}{}",
                                            if enemy.is_empty() { "（未识别）" } else { enemy.as_str() },
                                            if token { " 召唤" } else { "" }
                                        ),
                                    );
                                }
                            }
                        } else {
                            let ids = crate::netsniff::ids_raw();
                            match ids.get("337").copied() {
                                Some(n) => {
                                    let prev =
                                        LAST_337.swap(n, std::sync::atomic::Ordering::SeqCst);
                                    let delta = if n >= prev { n - prev } else { n };
                                    if delta > 0 && cur_round > 0 {
                                        b.note_self_leak_count(cur_round, delta as i32);
                                        crate::log_line(
                                            app,
                                            &format!(
                                                "[leaks] 自己 R{cur_round} +{delta}（337 累计 {n}，无正文）"
                                            ),
                                        );
                                    } else if prev == 0 && n > 0 {
                                        // 第一次读到：只建基线，同时留一行证明「抓包这条路通」
                                        crate::log_line(
                                            app,
                                            &format!(
                                                "[leaks] 337 基线 = {n}（抓包计数可用；之后按增量记）"
                                            ),
                                        );
                                    }
                                }
                                None => {
                                    // `stats.json` 里没有 `ids`（采集端还没写 / 字段被跳过）：写一次，
                                    // 免得又变成「什么都没发生」
                                    static NO_IDS: std::sync::atomic::AtomicBool =
                                        std::sync::atomic::AtomicBool::new(false);
                                    if !NO_IDS.swap(true, std::sync::atomic::Ordering::Relaxed) {
                                        crate::log_line(
                                            app,
                                            &format!(
                                                "[leaks] 抓包统计里没有 337（ids 共 {} 项）",
                                                ids.len()
                                            ),
                                        );
                                    }
                                }
                            }
                        }
                        // 联防中再次漏掉（`369 HelpBattleEnemyEscapeUp`，每帧一只）。它没有
                        // 敌人 id / 归属，只用来从「参与兜」里减掉 —— 归到最近一场联防的回合。
                        if has_wire {
                            let cutoff = LEAK_CUTOFF_MS.load(Ordering::Relaxed);
                            for ev in &events {
                                if ev.id != 369 || ev.ms < cutoff {
                                    continue;
                                }
                                {
                                    let mut seen =
                                        seen_leaks().lock().unwrap_or_else(|e| e.into_inner());
                                    if !seen.insert((ev.ms, ev.hex.clone())) {
                                        continue;
                                    }
                                }
                                let help_round = b.last_help_round.unwrap_or(cur_round);
                                if (1..=15).contains(&help_round) {
                                    *b.help_escaped.entry(help_round).or_insert(0) += 1;
                                }
                            }
                        }
                        // **诊断**：这一回合还有几只没反查到敌人、应出映射有多大/什么样本。
                        // 名字反查不出来时靠这几行定位（映射空 = `selfBattleInfo` 没读到）。
                        log_self_map_diag(app, h, b, cur_round, inst_enemy, c.status_addr, c.sd, bounty.as_ref());
                    }
                    // ---- ③ 漏怪明细（服务端 + 客户端，召唤物条目也算）----
                    let mut n_status = 0usize;
                    let mut n_chain = 0usize;
                    let mut escapes = match c.status_addr {
                        Some(a) => {
                            let v = read_escapes(h, a, cur_round);
                            n_status = v.len();
                            v
                        }
                        None => Vec::new(),
                    };
                    if let Some(ch) = chain.as_ref() {
                        // 客户端那份条目认不出归属时，把第一条的裸字写一次，够下次直接定位
                        if let Some(note) = ch.escapes_note.as_ref() {
                            if !CHAIN_ESCAPE_SURVEYED
                                .swap(true, std::sync::atomic::Ordering::Relaxed)
                            {
                                crate::log_line(
                                    app,
                                    &format!("[leaks] 客户端条目认不出归属：{note}"),
                                );
                            }
                        }
                        n_chain = ch.escapes.len();
                        escapes.extend(ch.escapes.iter().cloned().map(|mut e| {
                            e.round = cur_round;
                            e
                        }));
                    }
                    // 召唤物条目没有名字：按实例号高 16 位的标识符查表（ADR-0153）。
                    // 服务端 / 客户端两份都过一遍；补上名字后仍然算 token（界面上画「召唤」）。
                    for e in escapes.iter_mut() {
                        if e.enemy.is_empty() {
                            if let Some(n) = summon_name(&summon_map, e.inst) {
                                e.enemy = n;
                                e.token = true;
                            }
                        }
                    }
                    // **诊断**：每回合记一行「漏怪流水读到了几条」（`status` / 链上各多少）。
                    // 用户 2026-12-01 那局 R8 整回合 4 位玩家一条都没有（R7 15 条、R9 26 条），
                    // 自战漏因此全成了「未识别」—— 到底是 `status+0x58` 空、还是链上那份没认出来，
                    // 这一行直接给答案。
                    log_escape_diag(app, h, c.status_addr, cur_round, n_status, n_chain);
                    let self_index_now = scene.as_ref().map(|s| s.self_index).unwrap_or(0);
                    // **商店内存兜底**（ADR-0232）：网络 306 / 354 / 302 还没到时，内存里的
                    // `PreparationStatus.store` 通常已经是开局首屏 / 新回合那一版。
                    // 只在抓包侧没有同 (round, seq) 时才被采用；同键以网络状态为准。
                    if self_index_now > 0 {
                        if let Some(a) = c.status_addr {
                            if let Some(st) = read_shop_state_from_memory(h, a, self_index_now) {
                                crate::netsniff::offer_shop_state_from_memory(st);
                            }
                        }
                    }
                    let new_escapes = b.absorb_at(
                        status.as_ref().map(|s| s.round).unwrap_or(0),
                        boards,
                        escapes,
                        in_match,
                        self_index_now,
                        status.as_ref().map(|s| s.state).unwrap_or(-1),
                    );
                    // 新记到的漏怪写一行日志：下次实机对着游戏核「漏了几只 / 谁漏的」就够了
                    for e in new_escapes {
                        crate::log_line(
                            app,
                            &format!(
                                "[leaks] R{} P{} {} inst={}{}",
                                e.round,
                                e.owner,
                                e.enemy,
                                e.inst,
                                if e.token { " 召唤" } else { "" }
                            ),
                        );
                    }
                    // 场景数据（模式 / 首领 / 禁用盟约 / 战场）**整局不变**：抓到一份完整的就记住，
                    // 不再每拍复制（用户 2026-11-28：「抓到就应该记录下来，没必要每拍留一份」）。
                    // 结算那几拍 `SceneGameData` 常常已经没了，落盘时正好拿这份兜底。
                    if let Some(sc) = scene.as_ref() {
                        let complete = sc.mode_id.is_some() && !sc.banned_bonds.is_empty();
                        let had_complete = b
                            .last_scene
                            .as_ref()
                            .map(|p| p.mode_id.is_some() && !p.banned_bonds.is_empty())
                            .unwrap_or(false);
                        if b.last_scene.is_none() || (!had_complete && complete) {
                            b.last_scene = Some(sc.clone());
                        }
                    }
                    // 悬赏归属（谁因悬赏多了什么怪）：单独吃，跟着回合攒成流水
                    if let Some(bo) = &bounty {
                        let r = status.as_ref().map(|s| s.round).unwrap_or(0);
                        b.absorb_bounty(r, &bo.players);
                        // 谁选了第几张（直接读的，不是反推）—— 同一拍里 service 端 / 客户端两边都试过。
                        // **只有 `state=2 SP_PREPARE` 才是这一档的选卡**；其它阶段 `playersQueue`
                        // 是上一档留下来的（2026-11-28 那局被逐回合记了 13 遍）。
                        if let Some(sp) = bo.sp.as_ref() {
                            let in_sp = status.as_ref().map(|s| s.state) == Some(2);
                            b.absorb_sp_picks(r, &sp.picks, in_sp);
                        }
                    }
                    // **首领回合的干员输出**（ADR-0116）：按回合取最大值累计，同时把「读到了什么」
                    // 写一行 [`bossdmg`] 日志 —— 实机对游戏面板（前三名的百分比）就靠这一行。
                    // **换回合时把上一回合最后几击补回上一回合**（ADR-0204 §18）：`drain_boss_hits`
                    // 换桶那一拍取到的是上一场末尾的击，不回填的话记录页那一回合会短一截
                    // （2026-12-14 23:34 那局 R14：`跨回合丢26` 就这么丢过一次）。
                    if let Some((r, rows)) = take_boss_flush() {
                        b.absorb_boss_hits(r, &rows);
                    }
                    if let Some(st) = status.as_ref() {
                        // 上行那份「每棋子实例对领袖伤害」：**不挂在榜单下面**（非首领回合也可能有），
                        // 每拍都收一次，按回合取最大值（ADR-0204 §17）。
                        if !st.boss_hits.is_empty() {
                            b.absorb_boss_hits(st.round, &st.boss_hits);
                        }
                        if !st.boss_damage.is_empty() {
                            b.absorb_boss_damage(
                                st.round,
                                &st.boss_damage,
                                st.boss_hp,
                                &st.boss_players,
                                st.boss_hp_ratio,
                            );
                            b.absorb_boss_server(st.round, &st.players);
                            log_boss_damage(app, st, scene.as_ref());
                            // 同一拍把「我方表合计 vs 榜单我这几行」并排写一行（ADR-0203）：
                            // 结算那一拍两边的数都是最终值，差多少一目了然。
                            log_output_gap(
                                app,
                                st.round,
                                st.state,
                                self_index_now,
                                &st.char_output,
                                &st.boss_damage,
                            );
                        }
                        if !st.battle_pairs.is_empty() {
                            b.note_damage_pairs(st.round, &st.battle_pairs);
                        }
                        // **每个干员的总输出**（`charAdvancedStats`）：所有回合都收（不只首领回合），
                        // 记录页「全量」那段和榜单前三可以对照着看。
                        // 用的回合号是**这份数据自己的回合**（`char_output_round`）：备战期间输出卡
                        // 还挂着上一场那份，不能拿当前的 `st.round` 给它记账（ADR-0123）。
                        if !st.char_output.is_empty() && st.char_output_round > 0 {
                            b.note_char_output(st.char_output_round, &st.char_output);
                        }
                    }
                    let rec = b.snapshot(scene.as_ref().map(|s| s.self_index).unwrap_or(0));
                    // ---- 对局会话（ADR-0050）：开始时间 / 结束时间 / 阶段 / 结算落盘 ----
                    let now = now_secs();
                    if b.started_at == 0 {
                        b.started_at = now;
                    }
                    let phase = crate::settlement::session_phase_of(status.as_ref());
                    if (phase == "结算" || phase == "结束") && b.ended_at == 0 {
                        b.ended_at = now;
                    }

                    let mut pending_save = None;
                    let mut probe_path = None;
                    // 先抄一份：`Save` 分支登记 claim 之后不再做可能 panic 的分配。
                    let mut saved_path = b.saved_path.clone();
                    if b.ended_at > 0 && b.save_claim.is_none() {
                        let saved_in_memory = b.saved_path.clone();
                        let save_scene = scene.clone().or_else(|| b.last_scene.clone());
                        if saved_in_memory.is_none() {
                            // 盟约层数探针：这一局到此为止，把还没刷的「末拍」补进 app.log
                            flush_prep_bonds(app);
                        }
                        let seed = crate::settlement::seed_of(save_scene.as_ref(), b.seed);
                        let saved_on_disk = if saved_in_memory.is_none() {
                            matches_dir(app).and_then(|d| saved_seed_lookup(&d, seed))
                        } else {
                            None
                        };
                        let addr_fb = key.map(|a| format!("0x{a:X}")).unwrap_or_default();
                        let verdict = crate::settlement::observe(crate::settlement::DecisionInput {
                            records: &rec,
                            scene: save_scene.as_ref(),
                            status: status.as_ref(),
                            started_at: b.started_at,
                            ended_at: b.ended_at,
                            seed_fallback: b.seed,
                            addr_fallback: &addr_fb,
                            end_reason: crate::settlement::EndReason::Settle,
                            saved_in_memory: saved_in_memory.as_deref(),
                            saved_on_disk: saved_on_disk.as_deref(),
                        });
                        match verdict {
                            crate::settlement::Verdict::Save(draft) => {
                                // claim 在最后一步才写进 RecBook：之后不再做可能 panic 的事，
                                // 锁释放后马上用 SaveClaim guard 接管（ADR-0214）。
                                let token = SAVE_CLAIM_SEQ.fetch_add(1, Ordering::Relaxed) + 1;
                                b.save_claim = Some(token);
                                pending_save = Some((token, draft));
                            }
                            crate::settlement::Verdict::AlreadySaved(path) => {
                                if saved_in_memory.is_none() {
                                    b.saved_path = Some(path.clone());
                                    saved_path = Some(path.clone());
                                    probe_path = Some(path);
                                }
                            }
                            crate::settlement::Verdict::Nothing(crate::settlement::Why::Empty) => {
                                log_empty_settle(app, b.started_at, b.ended_at, "settle");
                            }
                            crate::settlement::Verdict::Nothing(_) => {}
                        }
                    }
                    Some(BookSnapshot {
                        rec,
                        started_at: b.started_at,
                        ended_at: b.ended_at,
                        seed: b.seed,
                        saved_path,
                        pending_save,
                        probe_path,
                    })
                }
                None => None,
            };
            // 锁在这里释放：称号等待 / 写文件都不再持有 RecBook。
            drop(guard);
            // 认领已经登记在 RecBook 里；**先**拿 guard 接管，后面的任何 panic 都能把
            // `save_claim` 清掉（ADR-0214）。
            let mut pending_claim = book
                .as_ref()
                .and_then(|b| b.pending_save.as_ref())
                .map(|(token, _)| SaveClaim::new(*token));

            match book {
                Some(mut book) => {
                    let phase = crate::settlement::session_phase_of(status.as_ref());
                    let mut saved_path = book.saved_path;
                    if let Some(path) = book.probe_path.take() {
                        // 磁盘索引已有、这次才发现的旧路径：探针只是补称号，不阻塞当前拍。
                        spawn_settle_titles_probe(app.clone(), path);
                    }
                    if let Some((token, mut draft)) = book.pending_save.take() {
                        let claim = pending_claim
                            .take()
                            .unwrap_or_else(|| SaveClaim::new(token));
                        // ADR-0192：结算屏可能只挂几秒，同步读一次称号（现在不再占 RecBook 锁）。
                        if phase == "结算" {
                            std::thread::sleep(Duration::from_millis(400));
                            if let Some(titles) = read_settle_titles(h, c.pid) {
                                draft.records.titles = titles.clone();
                                book.rec.titles = titles;
                            }
                        }
                        let clock = crate::settlement::SaveClock {
                            saved_at: now_secs(),
                            local_stamp: local_time_text(),
                        };
                        let env = crate::settlement::MatchEnv {
                            net_scene: crate::netsniff::snapshot(),
                            hud_run: load_hud_run(app),
                            rounds: saved_schedule_now(),
                        };
                        let plan = draft.plan(clock, env);
                        let path = write_match_plan(app, &plan);
                        if let Some(p) = path.clone() {
                            spawn_settle_titles_probe(app.clone(), p);
                        }
                        claim.finish(path.as_deref());
                        saved_path = path;
                    }
                    let sess = LiveSession {
                        started_at: book.started_at,
                        ended_at: book.ended_at,
                        phase,
                        saved: saved_path,
                        seed: scene.as_ref().map(|s| s.stage_seed).unwrap_or(book.seed),
                    };
                    let out = if book.rec.players.is_empty() && book.rec.escapes.is_empty() {
                        None
                    } else {
                        Some(book.rec)
                    };
                    (out, Some(sess))
                }
                None => (None, None),
            }
        };

        // 落盘认领把锁放开很久；期间若已被新的 start / stop 接管，旧文件可以写，但旧线程
        // 不要再把 `records` / `session` 写回全局快照（ADR-0214）。
        if !alive(my_epoch) {
            return Poll::Stopped;
        }

        // ② 阶段截止时刻**倒退** = 换了一局（同一局里每个阶段都是往后走的）
        if let Some(st) = &status {
            // ⑤ **回合停滞 + 对局还活着 = 读到旧对象**（2026-11-28 14:2x 实机冻 40 分钟）。
            //
            // 采集端把「最后一次 6101 包的时刻」写进 `stats.json`（心跳 3 秒一次，所以它就是
            // 「连接还活着吗」的权威信号）。这里拿它当**外部证据**：连接明明活着、`round` 却
            // 120 秒没动 —— 那只可能是内存里这个对象是旧的。和下面 ④（纯内存 180 s 兜底）互为备份。
            // 每 30 s 最多试一次，避免「重扫 → 还是它 → 再重扫」的空转。
            // **不能只看 `state ∈ {2, 3}`**：2026-11-28 21:29 那局读到的是个「还活着的旧状态」，
            // 它的 `state=5 联防作战`、`force_end` 早就过去了 —— 原来那条（只认备战）一次都没触发，
            // HUD 从 R10 冻到这一局结束（29 分钟）。现在只要**不是结算 / 结束**、截止时刻已经过去、
            // 连接还活着，就按「读到旧对象」处理（30 s 最多一次）。
            if !matches!(st.state, 7 | 8 | 9) && st.force_end > 0 {
                let now = now_secs();
                if LAST_ROUND_SEEN.load(Ordering::SeqCst) != st.round {
                    LAST_ROUND_SEEN.store(st.round, Ordering::SeqCst);
                    LAST_ROUND_AT.store(now, Ordering::SeqCst);
                } else {
                    let at = LAST_ROUND_AT.load(Ordering::SeqCst);
                    // **倒计时得先走完**（`now > force_end`）：真实备战里 `round` 不变是正常的，
                    // 2026-11-28 16:2x 那局就因为这个多扫了 8 次（120 s 一到、倒计时还在跑）。
                    //
                    // 2026-11-28 23:13 那局：120 s 太长（R9→R10、R13→R14 各滞后约 90 s）；
                    // 2026-11-29 01:00 那局又量了一次：40 s 时触发的 6 次**全都是真的**
                    // （重扫后 `state` 3→4 / 4→5，也就是缓存停在上一阶段），平均晚 16 s 才发现。
                    // 既然「`force_end` 已过 + 连接还活着」就是硬证据，12 s 余量够（给阶段切换留时间）；
                    // 30 s 的节流不变，所以不会因为这条多扫。
                    if at > 0
                        && now - at > 12
                        && now > st.force_end
                        && crate::netsniff::game_alive_within(30)
                    {
                        let last = LAST_PREPARE_RESCAN.load(Ordering::SeqCst);
                        if now > last && now - last > 30 {
                            LAST_PREPARE_RESCAN.store(now, Ordering::SeqCst);
                            why("对局还在（心跳正常）但回合停滞 12 s（读到旧对象）");
                            return Poll::Rescan;
                        }
                    }
                }
            }
            // ④ **备战阶段早就该结束了**（2026-11-28 14:2x 实机冻 40 分钟的那条）。
            //
            // 和下面 ③ 的区别：③ 是「每个 forceEnd 只扫一次」，扫完又扫到同一个旧对象就**认了**；
            // 这条**持续**每 30 s 重试一次 —— 真实备战最多 ~60 s，180 s 还没换阶段只可能是旧对象。
            if matches!(st.state, 2 | 3) && st.force_end > 0 {
                let now = now_secs();
                if now - st.force_end > PREPARE_STALE_SECS {
                    let last = LAST_PREPARE_RESCAN.load(Ordering::SeqCst);
                    if now > last && now - last > 30 {
                        LAST_PREPARE_RESCAN.store(now, Ordering::SeqCst);
                        why("备战阶段早已过期（读到旧对象）");
                        return Poll::Rescan;
                    }
                }
            }
            if st.force_end > 0 {
                if last_force_end > 0 && st.force_end < last_force_end - 5 {
                    return Poll::Rescan;
                }
                last_force_end = st.force_end;
                // ③ 「阶段早就该结束了」= 手上这个对象多半是上一局留下的（它活着、类也对，
                //    但内容永远停在那一刻）。每个 forceEndTs 只触发一次，避免阶段结束后每拍重扫。
                if now_secs() - st.force_end > STALE_PHASE_SECS
                    && LAST_STALE_FE.swap(st.force_end, Ordering::SeqCst) != st.force_end
                {
                    return Poll::Rescan;
                }
            }
        }

        let new_seed = scene.as_ref().map(|s| s.stage_seed).unwrap_or(0);
        let log_state = status.as_ref().map(|s| s.state);
        // ADR-0208：本局排期是否已经用 LoadingReadyUp 一次定稿；换局（seed 变）就当没冻。
        let frozen_now = with_state(|s| crate::snapshot::frozen_for(s, new_seed));
        // 冻结前：当前回合的服务端权威行在手时，读一次 LoadingReadyUp 的整局表。
        //
        // 前置条件只留三个真正与「拿这张表」有关的：
        //   · 已冻结就不再读；
        //   · 在对局阶段（state 2..=6）且当前回合在 1..=15；
        //   · auth（当前回合服务端权威行）非空 —— 它用来校验宿主表属不属于本局。
        //
        // **seed 不参与**：LRU 表的身份由当前回合 auth 校验，seed 只用于「换局时清冻结」。
        // 节流只在 `try_lru_schedule` 里按时间做；这里每拍都试，不靠 sig 变化才触发。
        let lru_now = if !frozen_now
            && matches!(log_state, Some(2..=6))
            && (1..=15).contains(&cur_round)
            && !auth.is_empty()
        {
            try_lru_schedule(app, h, &auth, cur_round)
        } else {
            None
        };
        let sig = format!(
            "{}|{}|{}|{}|{}|{}|{}",
            serde_json::to_string(&lru_now.is_some()).unwrap_or_default(),
            serde_json::to_string(&status).unwrap_or_default(),
            serde_json::to_string(&scene).unwrap_or_default(),
            serde_json::to_string(&records).unwrap_or_default(),
            serde_json::to_string(&session).unwrap_or_default(),
            serde_json::to_string(&bounty).unwrap_or_default(),
            serde_json::to_string(&(frozen_now, cur_round)).unwrap_or_default()
        );
        // 供下面「同一局只收一次工」用（`scene` 随后会被 move 进快照）
        let scene_seed_i64 = scene.as_ref().map(|sc| sc.stage_seed as i64).unwrap_or(0);
        // **进对局催一次相机探针**（ADR-0125 的上升沿）：不在对局里时它按退避空轮询
        // （一次定位要 70~90 s，不值得为菜单页一直扫），但开局不能等 2 min 才认机位。
        // 只认「非对局 → 对局」这个边沿，对局中途掉了地址就交给退避，别一直扫。
        {
            static WAS_IN_MATCH: std::sync::atomic::AtomicBool =
                std::sync::atomic::AtomicBool::new(false);
            let in_match = matches!(status.as_ref().map(|s| s.state), Some(3..=5));
            CAM_IN_MATCH.store(in_match, Ordering::Relaxed);
            if in_match {
                if !WAS_IN_MATCH.swap(true, Ordering::Relaxed) {
                    camera_probe_poke();
                }
            } else {
                WAS_IN_MATCH.store(false, Ordering::Relaxed);
            }
        }
        // 【心跳】每 10 s 写一行「这一拍到底读到了什么」。
        //
        // 「读数」只在值变化时写：poll 一旦卡住 / 线程没了，日志就完全沉默，事后分不清
        // 「值是稳定的」和「线程已经死了」。2026-12-06 23:41 那局整整 48 分钟没有一行数据，
        // 就是被这一点挡住 —— 有心跳能一眼看出 poll 还在转、只是 status 一直没读到。
        {
            static LAST_BEAT: std::sync::atomic::AtomicU64 =
                std::sync::atomic::AtomicU64::new(0);
            let now = now_ms();
            if now.saturating_sub(LAST_BEAT.load(Ordering::Relaxed)) >= 10_000 {
                LAST_BEAT.store(now, Ordering::Relaxed);
                let (sched_rows, sched_rounds) = with_state(|s| {
                    (
                        s.rounds.values().map(|v| v.len()).sum::<usize>(),
                        s.rounds.len(),
                    )
                });
                crate::log_line(
                    app,
                    &format!(
                        "[poll] state={:?} round={:?} status_addr={} chain={} sched={}/{} scene={} why={}",
                        status.as_ref().map(|s| s.state),
                        status.as_ref().map(|s| s.round),
                        c.status_addr.is_some(),
                        chain.is_some(),
                        sched_rows,
                        sched_rounds,
                        scene.is_some(),
                        last_why()
                    ),
                );
            }
        }
        if sig != last {
            last = sig;
            // 「读数」这一行要用的字段先抄出来（scene/status 随后会被 move 进快照）。
            let log_round = status.as_ref().map(|s| s.round);
            let log_scene = scene.is_some();
            let log_boss = scene
                .as_ref()
                .and_then(|s| s.boss_id.clone())
                .unwrap_or_else(|| "—".into());
            let log_players = records.as_ref().map(|r| r.players.len()).unwrap_or(0);
            let log_extra = bounty.as_ref().map(|b| b.extra_total).unwrap_or(-1);
            let log_owners = bounty.as_ref().map(|b| b.players.len()).unwrap_or(0);
            // 整局表定稿后的行数 / 回合数（写进「读数」一行；看板上的数字是这一份）
            let mut acc: (usize, usize) = (0, 0);
            with_state(|s| {
                // ADR-0208 / ADR-0213：整局表冻结、换局解除、当前回合权威行覆盖都由
                // `snapshot::apply_schedule` 一处决定；这里只负责传入这一拍的读数。
                let tick = crate::snapshot::ScheduleTick {
                    seed: new_seed,
                    lru: lru_now.as_ref(),
                    auth: &auth,
                    round: cur_round,
                };
                *s = crate::snapshot::apply_schedule(std::mem::take(s), tick);
                acc = (
                    s.rounds.values().map(|v| v.len()).sum(),
                    s.rounds.len(),
                );
                // 「扫描中」只在**真的在扫**的时候写；门外空转的那几拍是 `idle`。
                s.phase = if acc.0 == 0 && status.is_none() {
                    "scanning"
                } else {
                    "live"
                }
                .into();
                // 【诊断】当前回合的排期长什么样（每回合一行，ADR-0131）。
                if (1..=15).contains(&cur_round) {
                    static LAST_SCHED_ROUND: std::sync::atomic::AtomicI32 =
                        std::sync::atomic::AtomicI32::new(0);
                    if LAST_SCHED_ROUND.load(Ordering::Relaxed) != cur_round || lru_now.is_some() {
                        LAST_SCHED_ROUND.store(cur_round, Ordering::Relaxed);
                        let rows = s.rounds.get(&(cur_round as u32)).cloned().unwrap_or_default();
                        let body: Vec<String> = rows
                            .iter()
                            .map(|r| format!("{}×{}:t{}", r.key, r.count, r.kind))
                            .collect();
                        crate::log_line(
                            app,
                            &format!(
                                "[schedule] R{cur_round} seed={} n={} | {}",
                                s.rounds_seed,
                                rows.len(),
                                body.join(" ")
                            ),
                        );
                    }
                }
                s.status_addr = c.status_addr.unwrap_or(0);
                s.center_addr = c.center_addr.unwrap_or(0);
                s.status = status;
                s.scene = scene;
                s.bounty = bounty;
                s.records = records;
                s.session = session.clone();
                s.error = None;
                s.note = if acc.0 == 0 && s.scene.is_some() {
                    Some("准备阶段（对局还没开始）/ 刚进对局：整局排期在 LoadingReadyUp 可用后自动读".into())
                } else if acc.0 == 0 && s.status.is_none() {
                    Some("出怪表刚换过（换局 / 进新作战），正在重新读".into())
                } else {
                    None
                };
            });
            if let Some(lru) = &lru_now {
                crate::log_line(
                    app,
                    &format!(
                        "排期：LoadingReadyUp 整局一次定稿（{} 回合 / {} 行；当前回合 R{cur_round} 权威行校验通过）",
                        lru.len(),
                        lru.values().map(|v| v.len()).sum::<usize>()
                    ),
                );
            }
            // 【诊断】这一拍到底读到了什么（只在变化时写）。排查「某一段没数据」时，看这一行就知道
            // 是「压根没读到」还是「读到了但界面不画」；括号里是看板画的那份（整局表或当前回合权威行）。
            crate::log_line(
                app,
                &format!(
                    "读数：state={:?} round={:?} 排期{}行/{}回合 场景={} 首领={} 记录={}人 悬赏额外={} 归属={}人",
                    log_state, log_round, acc.0, acc.1, log_scene, log_boss, log_players, log_extra, log_owners,
                ),
            );
            publish(app);
        }

        // ⑧ 本局结算 + 对局记录**已经落盘** → 这一轮扫描的活儿干完了，自己收工（ADR-0052）。
        //    用户 2026-11-24 的口径：「到对局结算阶段，对战记录保存后之后自动关闭内存扫描」。
        //    判据用 `saved.is_some()`（**写成功才算**，写失败那份 ADR-0050 会下一拍重试）。
        if session.as_ref().map(|s| s.saved.is_some()).unwrap_or(false) {
            // 同一局**只收一次工**：`DONE_SEED` 记住已经为哪个 seed 收过（见那个 static 的注释）
            let seed = scene_seed_i64;
            let prev = DONE_SEED.swap(seed, Ordering::SeqCst);
            if seed == 0 || prev != seed {
                return Poll::Done;
            }
            // 同一局又点了一次「启动」：正常点读，别把「结算」再跳一遍
            with_state(|s| {
                if s.note.is_none() {
                    s.note = Some("这一局已经结算并落盘了（记录不会重复写）；等下一局".into());
                }
            });
        }

        // 字典连续读空 20 拍（10 s）= 这一份真的不能用了，重扫一次
        if dict_empty >= 20 {
            why("布阵字典连续 20 拍读不出条目");
            return Poll::Rescan;
        }
        // 排期还没定稿（整局表没拿到、当前回合也没有权威行）：按 10 s 一次的慢节奏重扫。
        // 不按 3 s 判据来，否则会一直「扫 5 GB → 等 3 s → 再扫」（2026-11-24 实测 38% CPU）。
        if with_state(|s| s.rounds.is_empty()) && ticks % 20 == 0 {
            why("慢重扫（10 s 一拍）");
            return Poll::Rescan;
        }
        // ③ 兜底：即对象一直「看起来还活着」（GC 没回收 / 被同样大小的对象复用），
        //    也最多 90 s 重扫一次 —— 「进新一局不更新」不能靠运气。
        if ticks % SAFETY_RESCAN_TICKS == 0 {
            why("兜底重扫（10 分钟）");
            return Poll::Rescan;
        }
        // **结算窗只有 0.3 s**（ADR-0174）：首领战（`state=6`）那一拍改用 100 ms 的轻探盯着 `state`，
        // 一翻到 7/8/9 就立刻回来跑整拍 —— 否则 500 ms 的轮询有一半概率整块错过结算对象
        // （2026-12-12 00:38 那局只抓到一拍，日志里 `[battle] R15 结束` 三天才 6 行就是这个原因）。
        if matches!(poll_state, Some(6)) {
            if let Some(a) = c.status_addr {
                for _ in 0..(POLL_MS / 100) {
                    if wait_ms(100, my_epoch) {
                        return Poll::Stopped;
                    }
                    if matches!(w::rd_i32(h, a + 0x14), Some(7 | 8 | 9)) {
                        break;
                    }
                }
                continue;
            }
        }
        if wait_ms(POLL_MS, my_epoch) {
            return Poll::Stopped;
        }
    }
}

/// **中途退出也要落盘**：队友全退 / 自己退时客户端不会走 `state=7 结算`，
/// 状态对象直接消失；采集端写的 `ended.json`（6101 断开 / 静默 45~120 s）就是这一局的终点。
///
/// 之前只认「结算 / 结束」两个阶段 → 用户 2026-11-28 19:09 那一局（三人退光、自己也退）
/// **一条记录都没留下**。这里在心跳确认停了之后，把记录本里攒到的内容按
/// `endReason = "abandoned"` 写一份，和正常结算落在同一个目录、同一份结构。
///
/// 返回 `true` = 这一局已经收尾（调用方负责置 done / 停线程）。
#[cfg(target_os = "windows")]
fn finalize_abandoned(app: &tauri::AppHandle) -> bool {
    let ended = crate::netsniff::ended_at();
    if ended == 0 {
        return false;
    }
    // 还有 6101 心跳 = 可能只是短抖动 / 重连中，别急着结算
    if crate::netsniff::game_alive_within(30) {
        return false;
    }
    let snap = snapshot_now();
    // 内存这边**正在点读**、并且明确停在「对局中」的某个阶段 → 结束信号不可信
    // （ADR-0060 同一条口径：抓包断了但游戏还在打，不能当退出）。
    //
    // 为什么要带 `phase == "live"`：退出对局后快照里的 `status` 可能还留着最后一拍
    // （`phase` 已经掉到 `scanning` / `idle`）—— 那种「旧的 4」不能挡住落盘，
    // 否则就退回 2026-11-28 那局「一条记录都没留下」。
    if snap.phase == "live"
        && matches!(
            snap.status.as_ref().map(|s| s.state),
            Some(2 | 3 | 4 | 5 | 6 | 100 | 101 | 102 | 103)
        )
    {
        return false;
    }
    let self_index = snap.scene.as_ref().map(|s| s.self_index).unwrap_or(0);
    let mut g = record_book(None, 0);
    let Some(b) = g.as_mut() else { return false };
    // 已经落过盘 / 这一局还没开始记（大厅里的残留）/ 另一拍正在写 → 不动
    if b.saved_path.is_some() || b.started_at == 0 || b.save_claim.is_some() {
        return false;
    }
    // `ended.json` 比这一局开始还早 = 上一局留下的信号，不是这一局的
    if (ended as i64) < b.started_at {
        return false;
    }
    if b.ended_at == 0 {
        b.ended_at = ended as i64;
    }
    let rec = b.snapshot(self_index);
    // 结算那几拍读不到场景 → 用最后一拍那份；地址也从它取，文件名就不会是 `-0`
    let save_scene = b.last_scene.clone();
    let seed = crate::settlement::seed_of(save_scene.as_ref(), b.seed);
    // 盟约层数探针：这一局到此为止，把还没刷的「末拍」补进 app.log
    flush_prep_bonds(app);
    let saved_on_disk = matches_dir(app).and_then(|d| saved_seed_lookup(&d, seed));
    let started = b.started_at;
    let ended_at = b.ended_at;
    let verdict = crate::settlement::observe(crate::settlement::DecisionInput {
        records: &rec,
        scene: save_scene.as_ref(),
        status: None,
        started_at: started,
        ended_at,
        seed_fallback: b.seed,
        addr_fallback: "",
        end_reason: crate::settlement::EndReason::Abandoned,
        saved_in_memory: b.saved_path.as_deref(),
        saved_on_disk: saved_on_disk.as_deref(),
    });
    let mut pending = None;
    let mut saved_path = None;
    match verdict {
        crate::settlement::Verdict::Save(draft) => {
            let token = SAVE_CLAIM_SEQ.fetch_add(1, Ordering::Relaxed) + 1;
            b.save_claim = Some(token);
            pending = Some((token, draft));
        }
        crate::settlement::Verdict::AlreadySaved(path) => {
            b.saved_path = Some(path.clone());
            saved_path = Some(path);
        }
        crate::settlement::Verdict::Nothing(crate::settlement::Why::Empty) => {
            log_empty_settle(app, started, ended_at, "abandoned");
        }
        crate::settlement::Verdict::Nothing(_) => {}
    }
    drop(g);

    if let Some((token, draft)) = pending {
        let claim = SaveClaim::new(token);
        let clock = crate::settlement::SaveClock {
            saved_at: now_secs(),
            local_stamp: local_time_text(),
        };
        let env = crate::settlement::MatchEnv {
            net_scene: crate::netsniff::snapshot(),
            // 快照里那份就是本局排期（中途退出时内存表可能还在，但口径统一用快照那份）
            hud_run: load_hud_run(app),
            rounds: snap.rounds.clone(),
        };
        let plan = draft.plan(clock, env);
        let path = write_match_plan(app, &plan);
        claim.finish(path.as_deref());
        saved_path = path;
    }
    let Some(path) = saved_path else { return false };
    crate::log_line(
        app,
        &format!("这一局中途退出（没有结算阶段）→ 已按「未结算」落盘：{path}"),
    );
    true
}

#[cfg(not(target_os = "windows"))]
fn worker(_app: &tauri::AppHandle, _my_epoch: u64) -> Result<WorkerEnd, String> {
    Err("这个平台读不了游戏内存".into())
}

// ---------------------------------------------------------------------------
// Windows 侧：只读 API 封装
// ---------------------------------------------------------------------------

/// 兜底重扫的节拍：500 ms × **1200 = 10 分钟**。
///
/// 为什么这么长：真正靠谱的换局信号是下面那三条（类指针、截止时刻倒退、表空），
/// 这条只是「三条全失效」时的最后保险。第一版是 90 s，等于正常打游戏时每 90 s 白扫一遍
/// 5 GB —— 用户 2026-11-23 反馈的「没开新一局也在扫」有一半是它。
const SAFETY_RESCAN_TICKS: u64 = 1200;

/// 「阶段早就该结束了」的容差（秒）：超过它还没换到下一阶段，就认为手上这个状态对象
/// 是**上一局留下的**（每局都会留一个活着的旧对象，类指针也对）。
const STALE_PHASE_SECS: i64 = 60;

/// 已经为哪个 `forceEndTs` 重扫过 —— 否则「阶段结束后」会每拍都重扫一遍。
static LAST_STALE_FE: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

/// **备战阶段**超过这么久（秒）还没换阶段，就认定读到的是旧对象。
///
/// 真实备战最多 ~60 s；留 3 倍余量。为什么单列一条：2026-11-28 14:2x 实机——R5 之后
/// 「对局根对象没了」，重扫又扫到**同一个旧对象**（`round` 永远 5、`state` 永远 3），
/// 而 `LAST_STALE_FE` 是「每个 forceEnd 只触发一次」→ 第二次扫到它就不再重扫了，
/// **HUD 冻了 40 分钟**。这条和它不同：**持续**每 30 s 重试一次，直到读到新对象。
const PREPARE_STALE_SECS: i64 = 180;
static LAST_PREPARE_RESCAN: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

/// 上一次看到的**回合号** / 它第一次出现的时刻 —— 判「回合停滞」用（配心跳做外部证据）。
static LAST_ROUND_SEEN: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
static LAST_ROUND_AT: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

/// **对局还活着、却一直读不到状态**这种重扫上一次触发的时刻（限流 60 s）。
///
/// 2026-11-28 17:25 实机：`300` 一到就开扫，扫到的却是**上一局残留的 `AutoChessDataCenter`**
/// —— 它算「本局身份」（ADR-0055），于是 poll 的 ①-0（缓存里没有身份才重扫）不成立；
/// 而这一份的 `SceneGameData` / `SceneStatus` 都已不在，`state` 连续 6 分钟是 `None`，
/// 排期只有正在被回收的残留行（74 → 13 行）。直到旧 DataCenter 被 GC（17:31:51）才重扫恢复。
///
/// 兜底判据：**外核心跳还活着**（`netsniff::game_alive_within`）+ 连续 `NO_STATUS_RESCAN_TICKS`
/// 拍读不到状态 —— 对局里状态对象必然存在，读不到就是缓存不对。大厅里手动开扫没有心跳，不会误触发。
static LAST_NO_STATUS_RESCAN: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
/// 连续多少拍没有状态就重扫（500 ms × 30 = 15 s）；重扫之间至少隔 60 s。
const NO_STATUS_RESCAN_TICKS: u32 = 30;
const NO_STATUS_RESCAN_GAP_SECS: i64 = 60;
/// 「链上状态在、但服务端状态对象」这一路的判据要**快得多**：轮询一拍本身要 1.5~6 s（读得多），
/// 30 拍就是 45 s 起步 —— 第一回合就这么被拖过去的（2026-12-03 19:33 实机：R1 整整 60 s
/// 没有状态对象，层数 / 权威出怪一条都没记到）。这里 4 拍 ≈ 5~10 s，重扫之间至少隔 20 s。
const NO_SERVER_STATUS_TICKS: u32 = 4;
const NO_SERVER_STATUS_GAP_SECS: i64 = 20;

/// 一次扫堆的结果。
#[cfg(target_os = "windows")]
struct Found {
    /// `AutoChessBattleSceneStatus` 实例（阶段 / 回合 / 倒计时 / 玩家 / 漏怪）
    status_addr: Option<usize>,
    /// 那个实例的类指针（缓存复用时拿它校验「对象还在不在」）
    status_class: u64,
    /// 持有 status 的协议对象（302 或 300；ADR-0152）：有了它，status 就是 `[proto+0x18]`
    proto_addr: Option<usize>,
    proto_class: u64,
    /// `true` = 300 的 `AllStateSyncDn`（槽在 `+0x18+0x48`），`false` = 302（`+0x18`）
    proto_is_allstate: bool,
    /// `SelfBattleRoundStatus` 实例（自战本回合的应出 / 已杀 / 已漏；ADR-0048）
    self_addr: Option<usize>,
    /// 那个实例的类指针（缓存复用时校验）
    self_class: u64,
    /// `SceneGameData` 实例（准备阶段也有：禁用盟约 / 首领 / selfIndex，ADR-0045）
    scene: Option<LiveScene>,
    scene_addr: Option<usize>,
    /// `SceneGameData` 的类指针（同上，缓存复用时校验）
    scene_class: u64,
    /// 客户端 `RunTimeScenePlayerData` ×4：布阵 / 盟约 / 金币（ADR-0047）
    runtime_players: Vec<(usize, u64)>,
    /// 客户端 `StaticScenePlayerData` ×4：昵称 / 策略
    static_players: Vec<(usize, u64)>,
    /// `ScenePlayerRunTimeData.data` 字典（4 位玩家的布阵；ADR-0047）
    runtime_dict: Option<usize>,
    runtime_dict_class: u64,
    /// `AutoChessBattleSceneData`（本局的**根**：状态 / 场景 / 排期 / 玩家都挂在它下面；ADR-0054）
    battle_scene: Option<usize>,
    battle_scene_class: u64,
    /// **本局信息**（`AutoChessDataCenter`，ADR-0055）：确认本局信息 / 选策略阶段**就已经有**，
    /// 那时 `SceneGameData` / 排期表都还不存在
    center: Option<usize>,
    center_class: u64,
}

/// 「像 Unix 时间戳」：秒（1.6e9~2.2e9）或毫秒（1.6e12~2.2e12）；0 = 服务端没给。
#[cfg(target_os = "windows")]
fn ts_plausible(ts: i64) -> bool {
    ts == 0
        || (1_600_000_000..2_200_000_000).contains(&ts)
        || (1_600_000_000_000..2_200_000_000_000).contains(&ts)
}

/// 候选要不要 0，要么是一个 8 字节对齐、落在合理地址区间里的指针。
/// （2026-11-23：自战回合状态的扫描撤下之后这个判据暂时没人用，留着给下一轮）
#[cfg(target_os = "windows")]
#[allow(dead_code)]
fn ptr_ok(x: u64) -> bool {
    x == 0 || ((0x1_0000..0x8000_0000_0000).contains(&x) && x & 7 == 0)
}

/// 读一个 List 的 `_size`（顺便校验 `_items` 是合法指针）。
#[cfg(target_os = "windows")]
fn list_size(h: w::Handle, lp: u64) -> Option<i32> {
    crate::memread::list_size(&LiveMem(h), lp)
}

/// 读 `AutoChessBattleSceneStatus`（不校验，点读用）。
///
/// 布局（随客户端构建变化）：
/// `+0x10 obUidIndex · +0x14 state · +0x18 round · +0x20 forceEndTs(Unix 秒) ·
///  +0x28 runtimePlayers(List) · +0x30 roundEnemies(List) · +0x50 selfBattleInfo ·
///  +0x58 helpBattleInfo(escapedEnemies) · +0x70 lastBattleResult · +0x78 settleBattleResult`
#[cfg(target_os = "windows")]
fn read_status(h: w::Handle, va: usize) -> Option<LiveStatus> {
    let state = w::rd_i32(h, va + 0x14)?;
    let round = w::rd_i32(h, va + 0x18)?;
    let force_end = w::rd_i64(h, va + 0x20)?;
    let mut players = Vec::new();
    let players_lp = w::rd_u64(h, va + 0x28).unwrap_or(0);
    if let Some(n) = list_size(h, players_lp) {
        let items = w::rd_u64(h, players_lp as usize + 0x10).unwrap_or(0);
        for i in 0..n.min(8) {
            let p = match w::rd_u64(h, items as usize + 0x20 + i as usize * 8) {
                Some(p) if p != 0 => p,
                _ => continue,
            };
            // AutoChessBattlePlayerRuntimeInfo: uidIndex@0x10 gameFinish@0x14 connectState@0x18
            //                                  shopLv@0x1C hp@0x20 state@0x24
            let Some(uid) = w::rd_i32(h, p as usize + 0x10) else { continue };
            let finish = w::rd_i32(h, p as usize + 0x14).unwrap_or(0) != 0;
            let connect = w::rd_i32(h, p as usize + 0x18).unwrap_or(0) != 0;
            let shop_lv = w::rd_i32(h, p as usize + 0x1C).unwrap_or(0);
            let hp = w::rd_i32(h, p as usize + 0x20).unwrap_or(0);
            let pstate = w::rd_i32(h, p as usize + 0x24).unwrap_or(0);
            // `AutoChessBattlePlayerRuntimeInfo.bossDamage@0x34`（ADR-0204 §16）
            let boss_damage = w::rd_i32(h, p as usize + 0x34).unwrap_or(0);
            players.push(LivePlayer {
                uid,
                hp,
                shop_lv,
                finish,
                connect,
                state: pstate,
                boss_damage,
            });
        }
    }
    // 联防：helpBattleInfo → escapedEnemies（List<AutoChessBattleEscapedEnemyInfo>）
    let mut escaped = 0;
    let hbi = w::rd_u64(h, va + 0x58).unwrap_or(0);
    if hbi != 0 {
        if let Some(lst) = w::rd_u64(h, hbi as usize + 0x10) {
            escaped = list_size(h, lst).unwrap_or(0);
        }
    }
    // 服务端给的顺序不保证（实测会从 u2 开始），按 uidIndex 排一下，界面上才稳定
    players.sort_by_key(|p| p.uid);
    Some(LiveStatus {
        state,
        round,
        force_end,
        players,
        escaped,
        self_total: 0,
        self_killed: 0,
        self_escaped: 0,
        kills: 0,
        enemy_escaped: 0,
        enemy_encountered: 0,
        addr: format!("0x{va:X}"),
        chain: false,
        boss_damage: Vec::new(),
        boss_total: 0,
        boss_hp: 0,
        boss_hp_ratio: -1.0,
        boss_hits: Vec::new(),
        boss_players: Vec::new(),
        battle_pairs: Vec::new(),
        char_output: Vec::new(),
        char_output_round: 0,
        battle_secs: 0.0,
        game_secs: 0.0,
        view_index: 0,
    })
}

/// 读 `SelfBattleRoundStatus`：`total@0x10 killed@0x30 escaped@0x34`。
#[cfg(target_os = "windows")]
fn read_self(h: w::Handle, va: usize) -> Option<(i32, i32, i32)> {
    let total = w::rd_i32(h, va + 0x10)?;
    let killed = w::rd_i32(h, va + 0x30)?;
    let escaped = w::rd_i32(h, va + 0x34)?;
    Some((total, killed, escaped))
}

// ---------------------------------------------------------------------------
// 悬赏 / 自战排期（ADR-0048 §9）
// ---------------------------------------------------------------------------

/// 一个 id 像不像话：ASCII 字母数字 / `_` / `-`，长度 3~64。
///
/// `read_str` 碰到指错的槽会给出乱码，闸在这里比在每个调用点各写一遍省事
/// （悬赏敌人 id 与机变 candidate id 都要过这一关）。
#[cfg(target_os = "windows")]
fn plausible_id(s: &str) -> bool {
    let n = s.len();
    (3..=64).contains(&n)
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// 服务端那份 `selfBattleInfo@0x50` → 本回合自战排期 **+ `instId → enemyId` 映射**。
///
/// `AutoChessBattleSelfBattleInfo.enemyInfos@0x10` 是 `List<AutoChessSelfBattleEnemyInfo>`，
/// 每条 `{enemyId@0x10, actionIndex@0x18, instIdList@0x20}` —— **一只怪一个 instId**，
/// 所以这一条的只数 = `instIdList` 的长度。这一份**已经**把排期和悬赏合并好了（服务器算的）。
///
/// 映射是给「自战漏怪明细」用的（用户 2026-12-01：「自战漏只有数量，没有明细，还不如之前」）：
/// 抓包 `337` 正文里只有 `enemyInstId`，靠这张表才知道漏的是哪一只。
///
/// 返回 `None` = 这个对象根本不在（不是「0 只」）；返回 `Some(空)` = 对象在但一条都没读到，
/// 调用方会退回档位表 —— 宁可不画也不假装。
#[cfg(target_os = "windows")]
fn bounty_enemies_of_status(
    h: w::Handle,
    va: usize,
) -> Option<(Vec<LiveBountyEnemy>, BTreeMap<i32, String>)> {
    // 先按 dump 偏移（0x50）试，读出来不是 `AutoChessBattleSelfBattleInfo` 就按类名扫（实机偏移会漂）
    let sbi = {
        let p = w::rd_u64(h, va + 0x50).unwrap_or(0);
        let ok = p != 0
            && w::rd_u64(h, p as usize)
                .and_then(|k| w::class_name(h, k))
                .is_some_and(|n| n == "AutoChessBattleSelfBattleInfo");
        if ok {
            p
        } else if let Some(o) = status_field_by_class(h, va, "AutoChessBattleSelfBattleInfo") {
            o as u64
        } else {
            status_list_by_elem_class(h, va, "AutoChessBattleSelfBattleInfo")
                .and_then(|lp| list_items(h, lp as u64, 1).first().copied())
                .unwrap_or(0)
        }
    };
    if sbi == 0 {
        return None;
    }
    let lp = w::rd_u64(h, sbi as usize + 0x10).unwrap_or(0);
    let mut out: Vec<LiveBountyEnemy> = Vec::new();
    let mut inst_enemy: BTreeMap<i32, String> = BTreeMap::new();
    for it in list_items(h, lp, 64) {
        let it = it as usize;
        let Some(id) = read_str(h, w::rd_u64(h, it + 0x10).unwrap_or(0)) else { continue };
        if !plausible_id(&id) {
            continue;
        }
        let action = w::rd_i32(h, it + 0x18).unwrap_or(0);
        let insts = list_i32(h, w::rd_u64(h, it + 0x20).unwrap_or(0), 64);
        let n = insts.len() as i32;
        if n <= 0 {
            // instIdList 读不到就当这一条没读到（不当成 0 只）
            continue;
        }
        for inst in insts {
            if inst > 0 {
                inst_enemy.insert(inst, id.clone());
            }
        }
        out.push(LiveBountyEnemy { enemy_id: id, action, count: n });
    }
    Some((out, inst_enemy))
}

/// **`ListDict<int, …>` 的那张表**：`_items@0x10` / `_size@0x18`，数组数据在 `+0x20`，
/// 每条 **16 字节**（`int key@0`、4 字节对齐填充、`i64 value@8`）。
///
/// 为什么不按 `List<T>` 读（2026-12-01 06:04 那局实测）：`SelfBattleData` 的 `+0x10`
/// 和 `+0x50` 各 4 条、键是 `4/1/2/3`（= 4 位玩家），按 8 字节步长读出来是
/// `[4, 0, ptr_lo, ptr_hi]` 这种「键 + 值」交错 —— 当成对象指针就全是垃圾，
/// 于是「应出」一直是 `n=0`。
#[cfg(target_os = "windows")]
fn list_dict_pairs(h: w::Handle, lp: u64, max: usize) -> Vec<(i32, u64)> {
    crate::memread::list_dict_pairs(&LiveMem(h), lp, max)
}

/// 一张 `List<SelfEnemyInfo>` → `[(enemyId, actionIndex, instId)]`（**一只一条**）。
///
/// 元素**已确认是 `SelfEnemyInfo` 对象**（2026-12-01 19:41 那局 `[selfdict]`：37 项、类名逐个认得出来），
/// 但 `旧版取证资料` 那份 `enemyId@0x10 · actionIndex@0x18 · instId@0x1C` 读不出串来 ——
/// 说明字段顺序/偏移和 dump 不一致。这里按「`{string enemyId; int actionIndex; int instId}`
/// 三格紧挨着」这个最可能的排布，把 enemyId 依次试 `0x10 / 0x18 / 0x20`，跟着取 `+8 / +12`；
/// 哪个偏移读得出 `enemy_*` 就用哪个（同一张表内只认一种，免得一项一个偏移）。
///
/// 只收 `enemy_*` 且看起来像 id 的串 —— 指错对象时宁可空着，也不把垃圾当敌人。
/// `SelfEnemyInfo` 的字段排布：`(enemyId 字符串, instId, actionIndex)` 三个偏移。
///
/// **2026-12-01 21:28 实机摊开（`[selfdict]`）**：
/// ```text
/// 项=SelfEnemyInfo +0x10=0x4c0[i32=1216] +0x18=String「enemy_1223_dmech_2」 +0x20=0x0 …
/// ```
/// → **`instId@0x10`、`actionIndex@0x14`、`enemyId@0x18`** —— 和 `旧版取证资料` 那份
/// `enemyId@0x10 / actionIndex@0x18 / instId@0x1C` **整组都不一样**（这一版字段重排了）。
/// 所以排布必须整组一起试：以前只挪 `enemyId` 的偏移、`inst/action` 仍按「紧跟 +8/+12」读，
/// 会读到 0，映射就一直是空。
#[cfg(target_os = "windows")]
const SELF_ENEMY_LAYOUTS: [(usize, usize, usize); 3] = [
    (0x18, 0x10, 0x14), // 2026-12-01 21:28 实机：inst / action / enemyId
    (0x10, 0x1C, 0x18), // 旧版取证资料 2.7.91 那一版
    (0x20, 0x28, 0x24), // 兜底：整体再后移 8 字节
];

/// 一张 `List<SelfEnemyInfo>` → `[(enemyId, actionIndex, instId)]`（**一只一条**）。
///
/// 只收 `enemy_*` 且 `instId > 0` 的项；先用前 8 项探出哪一组排布对，再按它整表读一遍
/// （不再每项试三种 —— 那是 2026-12-01 20:0x 把轮询拖卡的原因）。
#[cfg(target_os = "windows")]
fn self_enemy_infos_of(h: w::Handle, list_va: u64) -> Vec<(String, i32, i32)> {
    let items = list_items(h, list_va, 128);
    if items.is_empty() {
        return Vec::new();
    }
    let probe = items.len().min(8);
    let mut pick: Option<(usize, usize, usize)> = None;
    for &(o_id, o_inst, o_act) in SELF_ENEMY_LAYOUTS.iter() {
        let mut ok = 0usize;
        for it in items.iter().take(probe) {
            let it = *it as usize;
            if let Some(id) = read_str(h, w::rd_u64(h, it + o_id).unwrap_or(0)) {
                if id.starts_with("enemy_")
                    && plausible_id(&id)
                    && w::rd_i32(h, it + o_inst).unwrap_or(0) > 0
                {
                    let _ = o_act;
                    ok += 1;
                }
            }
        }
        if ok * 4 >= probe * 3 {
            pick = Some((o_id, o_inst, o_act));
            break;
        }
    }
    let Some((o_id, o_inst, o_act)) = pick else { return Vec::new() };
    let mut out = Vec::with_capacity(items.len());
    for it in items {
        let it = it as usize;
        let Some(id) = read_str(h, w::rd_u64(h, it + o_id).unwrap_or(0)) else { continue };
        if !id.starts_with("enemy_") || !plausible_id(&id) {
            continue;
        }
        let inst = w::rd_i32(h, it + o_inst).unwrap_or(0);
        if inst <= 0 {
            continue;
        }
        out.push((id, w::rd_i32(h, it + o_act).unwrap_or(0), inst));
    }
    out
}

/// `SelfEnemyInfo` 对象的**前几个槽**摊开（诊断用）：`+0x10..+0x30` 每格当 u64 / i32 / 字符串试。
///
/// 用途：`[selfdict]` 里只看得出「元素是 `SelfEnemyInfo`」，看不出 `enemyId` 到底在哪一格 ——
/// 这一段直接把它打出来，下一局照它对一次就能把偏移定下来。
#[cfg(target_os = "windows")]
fn self_enemy_info_slots_line(h: w::Handle, it: usize) -> String {
    let mut s = String::new();
    for o in [0x10usize, 0x18, 0x20, 0x28, 0x30, 0x38] {
        let wv = w::rd_u64(h, it + o).unwrap_or(0);
        let cls = w::rd_u64(h, wv as usize)
            .and_then(|k| w::class_name(h, k))
            .unwrap_or_default();
        let txt = read_str(h, wv).unwrap_or_default();
        let _ = std::fmt::Write::write_fmt(
            &mut s,
            format_args!(
                " +{o:#x}=0x{wv:x}[i32={}]{{cls}}{}{}",
                wv as i32,
                if cls.is_empty() { String::new() } else { format!("({cls})") },
                if txt.is_empty() { String::new() } else { format!("「{txt}」") }
            ),
        );
    }
    s
}

/// `SelfBattleData` 这两张 `ListDict<int uid, ?>` 里**每位玩家**的自战敌人清单。
///
/// 值那一格可能是 `List<SelfEnemyInfo>`，也可能挂着一层壳对象（这一版客户端两种都可能），
/// 所以先把值本身、再把它 `+0x10..+0x30` 几格都试一遍，**哪一格读得出 `SelfEnemyInfo`
/// 就用哪一格** —— 不靠猜偏移。
/// 已经试对了的候选格（`(data, off) → 候选下标`）：第一次解析时记下来，之后每拍直接走那一格。
///
/// 为什么要缓存：候选最多 6 个，每个都要整表解析；每拍全试一遍会把轮询循环拖到几秒一拍
/// （2026-12-01 20:0x 那局界面卡在 R3 不动，日志里两拍之间隔了几百秒）。
#[cfg(target_os = "windows")]
fn chain_pick_cache() -> &'static std::sync::Mutex<Option<(usize, usize, usize)>> {
    static PICK: std::sync::OnceLock<std::sync::Mutex<Option<(usize, usize, usize)>>> =
        std::sync::OnceLock::new();
    PICK.get_or_init(|| std::sync::Mutex::new(None))
}

#[cfg(target_os = "windows")]
fn self_enemy_lists_of(h: w::Handle, d: usize, off: usize) -> Vec<(i32, Vec<(String, i32, i32)>)> {
    let lp = w::rd_u64(h, d + off).unwrap_or(0);
    let pairs = list_dict_pairs(h, lp, 8);
    if pairs.is_empty() {
        return Vec::new();
    }
    let cached = *chain_pick_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let hit_idx = match cached {
        Some((cd, co, idx)) if cd == d && co == off => Some(idx),
        _ => None,
    };
    let mut out = Vec::new();
    let mut learned: Option<usize> = None;
    for (uid, v) in pairs {
        let v = v as usize;
        if !(0x1_0000..0x8000_0000_0000).contains(&v) || v & 7 != 0 {
            continue;
        }
        let mut cands: Vec<u64> = vec![v as u64];
        for o in [0x10usize, 0x18, 0x20, 0x28, 0x30] {
            if let Some(p) = w::rd_u64(h, v + o) {
                if (0x1_0000..0x8000_0000_0000).contains(&p) {
                    cands.push(p);
                }
            }
        }
        // 缓存命中就先试那一格（命中时不再逐个试，也就不会再跑内联排布那条兜底）
        let order: Vec<usize> = match hit_idx {
            Some(i) if i < cands.len() => std::iter::once(i)
                .chain((0..cands.len()).filter(move |x| *x != i))
                .collect(),
            _ => (0..cands.len()).collect(),
        };
        for idx in order {
            let c = cands[idx];
            let infos = self_enemy_infos_of(h, c);
            if !infos.is_empty() {
                out.push((uid, infos));
                if hit_idx.is_none() && learned.is_none() {
                    learned = Some(idx);
                }
                break;
            }
            if hit_idx.is_none() {
                // 也可能是**值类型内联**的排布（每项 16 字节，不是指针），试第二种
                let inline = self_enemy_structs_of(h, c);
                if !inline.is_empty() {
                    out.push((uid, inline));
                    break;
                }
            }
        }
    }
    if let Some(idx) = learned {
        let mut g = chain_pick_cache()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *g = Some((d, off, idx));
    }
    out
}

/// 一张 `List<T>` 但元素是**值类型内联**（没有单独的 Il2Cpp 对象）的排布：
/// 数组数据从 `items+0x20` 起，每项 **16 字节**（`enemyId string@0`、`actionIndex@0x8`、`instId@0xC`）。
///
/// 为什么两种都要试：2026-12-01 17:09 那局实测「每人那张表 41 项、值类型是 `List`1`」，
/// 但按引用类型（元素是指向 `SelfEnemyInfo` 对象的指针）去读，一项都读不出敌人 id ——
/// 说明这一版可能是内联排布。两种都试一遍，哪种读得出敌人 id 就用哪种，不猜。
#[cfg(target_os = "windows")]
fn self_enemy_structs_of(h: w::Handle, list_va: u64) -> Vec<(String, i32, i32)> {
    let mut out = Vec::new();
    if list_va == 0 {
        return out;
    }
    let Some(n) = w::rd_i32(h, list_va as usize + 0x18) else { return out };
    if !(0..=512).contains(&n) {
        return out;
    }
    let Some(arr) = w::rd_u64(h, list_va as usize + 0x10) else { return out };
    if arr == 0 {
        return out;
    }
    for i in 0..(n as usize).min(128) {
        let base = arr as usize + 0x20 + i * 16;
        let Some(idp) = w::rd_u64(h, base) else { continue };
        let Some(id) = read_str(h, idp) else { continue };
        if !id.starts_with("enemy_") || !plausible_id(&id) {
            continue;
        }
        out.push((
            id,
            w::rd_i32(h, base + 8).unwrap_or(0),
            w::rd_i32(h, base + 12).unwrap_or(0),
        ));
    }
    out
}

/// 「这一拍要出的怪」这份解析结果的缓存：**签名没变就直接复用**。
///
/// 签名只看「两张 ListDict 的指针 + 每条 value 指针 + 每张表的长度」（约 30 次点读）——
/// 够用：内容一旦变了指针或长度必变。为什么必须缓存：整表解析是几百次点读，
/// 而 `bounty_enemies_of_chain` 是每拍都调用的（2026-12-01 20:0x 那局就是被这个拖到卡在 R3）。
#[cfg(target_os = "windows")]
fn chain_parse_cache(
) -> &'static std::sync::Mutex<
    Option<(
        usize,
        Vec<(usize, usize, i32)>,
        Vec<LiveBountyEnemy>,
        BTreeMap<i32, String>,
    )>,
> {
    static CACHE: std::sync::OnceLock<
        std::sync::Mutex<
            Option<(
                usize,
                Vec<(usize, usize, i32)>,
                Vec<LiveBountyEnemy>,
                BTreeMap<i32, String>,
            )>,
        >,
    > = std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(None))
}

#[cfg(target_os = "windows")]
fn chain_sig(h: w::Handle, data: usize) -> Vec<(usize, usize, i32)> {
    let mut sig = Vec::new();
    for off in [0x10usize, 0x50] {
        let lp = w::rd_u64(h, data + off).unwrap_or(0) as usize;
        sig.push((off, lp, 0));
        for (uid, val) in list_dict_pairs(h, lp as u64, 8) {
            let n = w::rd_i32(h, val as usize + 0x18).unwrap_or(-1);
            sig.push((uid as usize, val as usize, n));
        }
    }
    sig
}

/// 链上那份 `SelfBattleData`（`AutoChessBattleSceneData +0x48` → `data@0x18`）→
/// 本回合**自己**要出的怪 **+ `instId → enemyId` 映射**（**全场 4 位玩家**的 inst 都进映射）。
///
/// 结构（2026-12-01 06:04 那局 `[selfdict]` 实机摊开）：
/// `enemyInfos` 是 **`ListDict<int uid, List<SelfEnemyInfo>>`**（4 条，键 = 玩家序号），
/// 不是 旧版取证资料 说的 `List<SelfEnemyInfo>`；`SelfEnemyInfo{enemyId@…, actionIndex@…,
/// instId@…}` **一只一条** —— 所以按 `(enemyId, action)` 合并只数。
///
/// 为什么映射要收 4 个人的：实例号整场唯一，`337`/联防流水里只给 inst，
/// **谁漏的都一样要反查成敌人 id**。
#[cfg(target_os = "windows")]
fn bounty_enemies_of_chain(
    h: w::Handle,
    sd: usize,
    self_index: i32,
) -> Option<(Vec<LiveBountyEnemy>, BTreeMap<i32, String>)> {
    let data = module_data(h, sd, 0x48)?;
    // 签名没变就复用上一拍的结果（整表解析很贵，见 `chain_parse_cache`）
    let sig = chain_sig(h, data);
    {
        let g = chain_parse_cache().lock().unwrap_or_else(|e| e.into_inner());
        if let Some((cd, csig, enemies, map)) = g.as_ref() {
            if *cd == data && *csig == sig {
                return Some((enemies.clone(), map.clone()));
            }
        }
    }
    let mut acc: BTreeMap<(i32, String), i32> = BTreeMap::new();
    let mut inst_enemy: BTreeMap<i32, String> = BTreeMap::new();
    let mut got_any = false;
    // `+0x10` 是主力；`+0x50` 是同一形状的另一张表，`+0x10` 空时兜底
    for off in [0x10usize, 0x50] {
        let lists = self_enemy_lists_of(h, data, off);
        if lists.is_empty() {
            continue;
        }
        got_any = true;
        for (uid, infos) in lists {
            // 「应出」只算自己那条；映射把 4 个人都收进来
            let mine = self_index <= 0 || uid == self_index;
            for (id, action, inst) in infos {
                if inst > 0 && plausible_id(&id) {
                    inst_enemy.insert(inst, id.clone());
                }
                if mine {
                    *acc.entry((action, id)).or_insert(0) += 1;
                }
            }
        }
    }
    // 老路兜底：`+0x10` 直接就是 `List<SelfEnemyInfo>`（旧版取证资料 那一版排布）
    if !got_any {
        let lp = w::rd_u64(h, data + 0x10).unwrap_or(0);
        for (id, action, inst) in self_enemy_infos_of(h, lp) {
            if inst > 0 {
                inst_enemy.insert(inst, id.clone());
            }
            *acc.entry((action, id)).or_insert(0) += 1;
        }
    }
    let enemies: Vec<LiveBountyEnemy> = acc
        .into_iter()
        .map(|((action, enemy_id), count)| LiveBountyEnemy { enemy_id, action, count })
        .collect();
    {
        let mut g = chain_parse_cache().lock().unwrap_or_else(|e| e.into_inner());
        *g = Some((data, sig, enemies.clone(), inst_enemy.clone()));
    }
    Some((enemies, inst_enemy))
}

/// `preparationStatus@0x40.effectEnemies@0x60` → 本回合**因悬赏额外加的**怪。
///
/// `List<AutoChessBattleEffectEnemyInfo>`，每条 `{effectInstId@0x10, enemyId@0x18, count@0x20}`。
/// 客户端那份 `PrepareStateData`（链上 `+0x38`）只带商店和自选，**不存这一份**，所以只能从服务端状态读。
///
/// 返回 `None` = 这一份**没读到**（`preparationStatus` 对象不在 / `+0x60` 那格不是一张表 /
/// 表头对不上）；返回 `Some(空)` = 表在、就是空的（本回合确实没有额外悬赏怪）。
/// 这两句必须分开说 —— UI 上「本回合没加」和「没读到」是两句话（ADR-0057）。
#[cfg(target_os = "windows")]
fn bounty_extra_of_status(h: w::Handle, va: usize, self_index: i32) -> Option<Vec<LiveBountyEnemy>> {
    // `preparationStatus` 在这一版客户端是 **`List<AutoChessBattlePreparationStatus>`（每人一条）**，
    // 不是 dump 说的单个对象（2026-11-25 R5 实测：`+0x40` 是 4 条的 List，元素类
    // `AutoChessBattlePreparationStatus`）。所以要挑**自己那条**（`uidIndex == selfIndex`）。
    let prep = prep_entry_of(h, va, self_index)?;
    effect_enemies_of_entry(h, prep)
}

/// `preparationStatus` 那张表里的**全部玩家条目**：`[(uid, 条目地址)]`。
///
/// 这条链以前只用来挑「自己那条」，于是「谁选的悬赏」这个信息被丢掉了 —— 但表本身是每人一条的
/// （2026-11-26 读 `bounty_extra_of_status` 时确认：`+0x10` 是 `uidIndex`）。
#[cfg(target_os = "windows")]
fn prep_entries_of_status(h: w::Handle, va: usize) -> Vec<(i32, usize)> {
    let Some(lp) = status_list_by_elem_class(h, va, "AutoChessBattlePreparationStatus") else {
        // 老布局：`+0x40` 直接是一个对象（不是每人一条的表）
        return match status_field_by_class(h, va, "AutoChessBattlePreparationStatus") {
            Some(p) => vec![(w::rd_i32(h, p + 0x10).unwrap_or(0), p)],
            None => Vec::new(),
        };
    };
    let mut out = Vec::new();
    for it in list_items(h, lp as u64, 8) {
        let it = it as usize;
        out.push((w::rd_i32(h, it + 0x10).unwrap_or(0), it));
    }
    out
}

/// 从**服务端状态对象**里读本机那一条 `PreparationStatus` 的商店前缀（`store` + `charChess`）。
///
/// 这是网络旁路的兜底来源：`306` / `354` 还没到（开局首屏、回合刚翻页、刷新回包前）时，
/// 内存里的 `store` 已经是新的。字段与 `read_shop_state` 同构：
/// `store@prep+0x20 → level@0x10 coin@0x14 upgradePrice@0x18 refreshPrice@0x1C
/// isSpecialGoods@0x20 freeRefreshCnt@0x24 specialRefresh@0x28 goods@0x30 refreshSeq@0x38`；
/// `goods[]` 每格 `chessIdentifier@0x10 slotId@0x14 price@0x18 isFrozen@0x1C`；
/// `charChess@prep+0x28` 的每枚取 `instId@0x10 chessIdentifier@0x20 soldPrice@0x28`。
///
/// 只收形状完全对得上的对象（类名 / 计数 / 值域），读不出来就返回 `None`：
/// 这是「补空窗」的兜底，不是新的权威来源（同 key 仍以网络状态为准，见 `offer_shop_state_from_memory`）。
#[cfg(target_os = "windows")]
fn read_shop_state_from_memory(
    h: w::Handle,
    status_va: usize,
    self_index: i32,
) -> Option<crate::netsniff::ShopMemoryState> {
    use crate::netsniff::{ShopCharState, ShopGoodEvent, ShopMemoryState};

    let (uid, prep) = prep_entries_of_status(h, status_va)
        .into_iter()
        .find(|(uid, _)| *uid == self_index)?;
    let round = w::rd_i32(h, prep + 0x18)?;
    if !(1..=15).contains(&round) {
        return None;
    }
    let store_va = w::rd_u64(h, prep + 0x20)? as usize;
    if store_va < 0x10000 {
        return None;
    }
    let cls = w::rd_u64(h, store_va)?;
    if w::class_name(h, cls).as_deref() != Some("AutoChessBattleStoreInfo") {
        return None;
    }
    let level = w::rd_i32(h, store_va + 0x10)?;
    let coin = w::rd_i32(h, store_va + 0x14)?;
    let upgrade_price = w::rd_i32(h, store_va + 0x18)?;
    let refresh_price = w::rd_i32(h, store_va + 0x1c)?;
    let goods_type = w::rd_i32(h, store_va + 0x20)?;
    let free_refresh_cnt = w::rd_i32(h, store_va + 0x24)?;
    let special_refresh = (w::rd_i32(h, store_va + 0x28)? & 0xFF) != 0;
    let seq = w::rd_i32(h, store_va + 0x38)?;
    if !(1..=6).contains(&level)
        || !(0..=3).contains(&goods_type)
        || !(0..=255).contains(&seq)
        || coin < 0
    {
        return None;
    }
    let goods_lp = w::rd_u64(h, store_va + 0x30)?;
    let n = list_size(h, goods_lp)?;
    if !(1..=12).contains(&n) {
        return None;
    }
    let mut goods = Vec::with_capacity(n as usize);
    for it in list_items(h, goods_lp, n as usize) {
        let it = it as usize;
        let chess = w::rd_i32(h, it + 0x10)?;
        let slot = w::rd_i32(h, it + 0x14)?;
        let price = w::rd_i32(h, it + 0x18)?;
        let frozen = (w::rd_i32(h, it + 0x1c)? & 0xFF) != 0;
        if !(0..=32767).contains(&chess)
            || !(0..=15).contains(&slot)
            || !(0..=99).contains(&price)
        {
            return None;
        }
        goods.push(ShopGoodEvent { slot, chess, price, frozen });
    }
    let chars_lp = w::rd_u64(h, prep + 0x28)?;
    let nc = list_size(h, chars_lp)?;
    if !(0..=64).contains(&nc) {
        return None;
    }
    let mut chars = Vec::with_capacity(nc as usize);
    for it in list_items(h, chars_lp, nc as usize) {
        let it = it as usize;
        let inst = w::rd_i32(h, it + 0x10)?;
        let chess = w::rd_i32(h, it + 0x20)?;
        let sold = w::rd_i32(h, it + 0x28)?;
        if inst < 0 || !(0..=32767).contains(&chess) || !(0..=99).contains(&sold) {
            return None;
        }
        chars.push(ShopCharState { inst, chess, sold_price: sold });
    }
    Some(ShopMemoryState {
        uid_index: uid,
        round,
        seq,
        level,
        coin,
        upgrade_price,
        refresh_price,
        goods_type,
        free_refresh_cnt,
        special_refresh,
        goods,
        chars,
    })
}

/// 挑「自己那条」prep 条目（读不到自己就退回第一条，保持老行为）。`None` = 表都没有。
#[cfg(target_os = "windows")]
fn prep_entry_of(h: w::Handle, va: usize, self_index: i32) -> Option<usize> {
    let entries = prep_entries_of_status(h, va);
    if entries.is_empty() {
        return None;
    }
    entries
        .iter()
        .find(|(uid, _)| self_index > 0 && *uid == self_index)
        .or_else(|| entries.first())
        .map(|(_, a)| *a)
}

/// 一条 prep 条目上的 `effectEnemies@0x60` → 这一位玩家因悬赏额外加来的怪。
///
/// 返回 `None` = **没读到**（那格不是表 / 表头对不上），`Some(空)` = 表在、就是空的。
#[cfg(target_os = "windows")]
fn effect_enemies_of_entry(h: w::Handle, prep: usize) -> Option<Vec<LiveBountyEnemy>> {
    let lp = w::rd_u64(h, prep + 0x60).unwrap_or(0);
    // 表头核一遍再下结论：`+0x60` 在实机上确实是这张表（2026-11-25 R9/R11 备战读到过 1 只），
    // 但字段偏移漂过一次（`selfBattleInfo` / `preparationStatus` 都漂过），所以还要认
    // 「它指向的是 `List`1`、`_size` 说得通」；对不上宁可报「没读到」，不许报「没有」。
    if lp == 0
        || w::rd_u64(h, lp as usize)
            .and_then(|k| w::class_name(h, k))
            .as_deref()
            != Some("List`1")
    {
        return None;
    }
    let size = w::rd_i32(h, lp as usize + 0x18).unwrap_or(-1);
    let items = w::rd_u64(h, lp as usize + 0x10).unwrap_or(0);
    if !(0..=64).contains(&size) || (size > 0 && items == 0) {
        return None;
    }
    let mut out = Vec::new();
    for it in list_items(h, lp, 32) {
        let it = it as usize;
        let Some(id) = read_str(h, w::rd_u64(h, it + 0x18).unwrap_or(0)) else { continue };
        if !plausible_id(&id) {
            continue;
        }
        let count = w::rd_i32(h, it + 0x20).unwrap_or(0);
        if count <= 0 {
            continue;
        }
        out.push(LiveBountyEnemy { enemy_id: id, action: w::rd_i32(h, it + 0x10).unwrap_or(0), count });
    }
    // 表里明明有 `size` 条、却一条都没解析出来 = 字段排布不对，不是「空表」
    if size > 0 && out.is_empty() {
        return None;
    }
    Some(out)
}

/// **每位玩家**因悬赏额外加来的怪（`preparationStatus` 逐条读）。
///
/// 这是目前唯一能回答「谁选了哪个悬赏」的内存证据：悬赏卡的载荷里就带 `enemyId`
/// （`autochess_bounties.json` 的 `enemyId`），把这里的 id 对回去就是那张卡。
/// 只对「真的往场上加了怪」的悬赏有效（纯增益类不出现在这张表里）。
#[cfg(target_os = "windows")]
fn bounty_players_of_status(h: w::Handle, va: usize) -> Vec<LiveBountyPlayer> {
    let mut out = Vec::new();
    for (uid, prep) in prep_entries_of_status(h, va) {
        let Some(enemies) = effect_enemies_of_entry(h, prep) else { continue };
        if enemies.is_empty() {
            continue; // 这一位这一回合没有额外怪：不占位
        }
        out.push(LiveBountyPlayer { uid, enemies });
    }
    out.sort_by_key(|p| p.uid);
    out
}

/// **两拍确认**：悬赏归属只认「连续两拍一样」的那一份。
///
/// 2026-11-26 实机（用户报「R11 我选的重弩突袭者，显示的是拥霜羽兽，后来又改回来了」）：
/// `preparationStatus` 换对象的那一两拍会读到**上一份残留**（上一回合 / 别人的那条），
/// 而 `effectEnemies` 是「谁选了哪张卡」的唯一证据，抖一拍就等于把归属记到别的卡上。
/// 这里做一道最便宜的闸：同一个读数要连续出现两次才认；空读数（没读到 / 确实为空）直接放行，
/// 免得清空也跟着延迟。
#[cfg(target_os = "windows")]
fn bounty_settled(b: Option<LiveBounty>) -> Option<LiveBounty> {
    fn sig(b: &LiveBounty) -> String {
        b.players
            .iter()
            .map(|p| {
                let mut s = format!("{}:", p.uid);
                for e in &p.enemies {
                    s.push_str(&format!("{}x{},", e.enemy_id, e.count));
                }
                s
            })
            .collect::<Vec<_>>()
            .join("|")
    }
    static LAST: OnceLock<Mutex<String>> = OnceLock::new();
    let Some(cur) = b.as_ref() else { return None };
    if cur.players.is_empty() {
        *LAST.get_or_init(|| Mutex::new(String::new())).lock().unwrap_or_else(|e| e.into_inner()) =
            String::new();
        return b;
    }
    let s = sig(cur);
    let mut g = LAST.get_or_init(|| Mutex::new(String::new())).lock().unwrap_or_else(|e| e.into_inner());
    if *g == s {
        return b; // 连续两拍一样 → 认
    }
    *g = s;
    // 第一拍：先不认（前端会说「没读到」，下一拍就认了）
    None
}

/// **临时诊断**：把服务端状态对象上「悬赏那几格」的原始字段整段摊出来。
///
/// 2026-11-27 实机：同一台机器上，前一局 R3/R9/R11 能读到 `归属=4人`，下一局同样的回合却
/// `悬赏额外=-1`（= `read_bounty` 整个返回 `None`）——说明状态对象内部那几格的偏移**不是稳定的**，
/// 或者那个状态对象是另一个版本。要定字段只能拿那一刻的原始字。
#[cfg(target_os = "windows")]
fn bounty_raw_dump(h: w::Handle, va: usize, round: i32, state: i32) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    let _ = writeln!(out, "悬赏原始字段（status 0x{va:X} · R{round} · state={state}）");
    let cls_of = |p: u64| -> String {
        if p == 0 {
            return String::new();
        }
        w::rd_u64(h, p as usize)
            .and_then(|k| w::class_name(h, k))
            .unwrap_or_default()
    };
    for off in [0x38usize, 0x40, 0x48, 0x50, 0x58, 0x60, 0x68, 0x70, 0x78, 0x80] {
        let p = w::rd_u64(h, va + off).unwrap_or(0);
        let cn = cls_of(p);
        let extra = if cn == "List`1" {
            format!(" size={}", w::rd_i32(h, p as usize + 0x18).unwrap_or(-1))
        } else {
            String::new()
        };
        let _ = writeln!(out, "  +{off:#04x} = 0x{p:X} 类={cn}{extra}");
    }
    if let Some(lp) = status_list_by_elem_class(h, va, "AutoChessBattlePreparationStatus") {        let size = w::rd_i32(h, lp as usize + 0x18).unwrap_or(-1);
        let _ = writeln!(out, "  preparationStatus List 0x{lp:X} size={size}");
        for it in list_items(h, lp as u64, 8) {
            let it = it as usize;
            let uid = w::rd_i32(h, it + 0x10).unwrap_or(-1);
            let _ = writeln!(out, "    条目 0x{it:X} uid={uid}");
            for off in [0x18usize, 0x20, 0x28, 0x30, 0x38, 0x40, 0x48, 0x50, 0x58, 0x60, 0x68, 0x70] {
                let p = w::rd_u64(h, it + off).unwrap_or(0);
                let cn = cls_of(p);
                let extra = if cn == "List`1" {
                    format!(" size={}", w::rd_i32(h, p as usize + 0x18).unwrap_or(-1))
                } else {
                    String::new()
                };
                let _ = writeln!(out, "      +{off:#04x} = 0x{p:X} 类={cn}{extra}");
            }
            // `effectEnemies@0x60`：**这一位玩家因悬赏额外加来的怪** —— 「谁选了哪张卡」的唯一内存证据，
            // 整条摊开（含 `+0x10` 的 action / `+0x18` 的敌人 id / `+0x20` 的只数），
            // 用来核「先显示成别的卡、后来自愈」到底是读到了上一份残留还是字段错位。
            let en = w::rd_u64(h, it + 0x60).unwrap_or(0) as usize;
            if en != 0 && cls_of(en as u64) == "List`1" {
                for (n, ei) in list_items(h, en as u64, 16).into_iter().enumerate() {
                    let ei = ei as usize;
                    let id = read_str(h, w::rd_u64(h, ei + 0x18).unwrap_or(0)).unwrap_or_default();
                    let _ = writeln!(
                        out,
                        "      effectEnemies[{n}] 0x{ei:X} +0x10={} +0x18=\"{id}\" +0x20={}",
                        w::rd_i32(h, ei + 0x10).unwrap_or(-1),
                        w::rd_i32(h, ei + 0x20).unwrap_or(-1)
                    );
                }
            }
        }
    } else {
        let _ = writeln!(out, "  （没找到 AutoChessBattlePreparationStatus 的 List）");
    }
    // **谁选了第几张**（机变现场：`specialPreparation@0x38`；客户端模块那条另走 `sp_prep_of_chain`）
    match sp_prep_of_status(h, va) {
        Some(sp) => {
            let _ = writeln!(
                out,
                "  specialPreparation spId={:?} curr={} coop={} 候选{} 人{}",
                sp.sp_id,
                sp.curr,
                sp.coop,
                sp.options.len(),
                sp.picks.len()
            );
            for o in &sp.options {
                let _ = writeln!(out, "    候选 slot={} price={} id={}", o.slot_id, o.price, o.unit_id);
            }
            for p in &sp.picks {
                let _ = writeln!(
                    out,
                    "    选卡 uid={} choice={} → {:?} slot={}",
                    p.uid, p.choice, p.unit_id, p.slot_id
                );
            }
        }
        None => {
            let _ = writeln!(out, "  specialPreparation：空壳（服务端没下发 / 不在选卡阶段）");
        }
    }
    out
}

/// `globalBattleEffects@0x78` → 已生效的悬赏效果 id。
///
/// `List<AutoChessBattleSpecialEffect>`，每条 `{effectInstId@0x10, effectId@0x18, affectedUidIndex@0x20}`。
/// `effectId` 应当就是 `autochess_bounties.json` 里那条悬赏的 `key`（`enemyInitial_1`）——
/// 2026-11-25 的探针只在结算局抓到过空表，等实机 R3 再核一次映射（ADR-0048 §9）。
///
/// ⚠️ **这一格搬过家**（2026-11-27 按现行客户端核对）：
/// 09-24 构建是 `+0x68 specialEffects`；10-23 构建变成 `+0x68 lastBattleResult`（`List<…LastBattleResult>`）、
/// `+0x70 settleBattleResult`、**`+0x78 globalBattleEffects`**。所以 0x68 已经不是它了 ——
/// 现在先按「第一个元素的类名」找，找不到才退回 0x78。
#[cfg(target_os = "windows")]
fn bounty_effects_of_status(h: w::Handle, va: usize) -> Vec<String> {
    let lp = status_list_by_elem_class(h, va, "AutoChessBattleSpecialEffect")
        .map(|p| p as u64)
        .unwrap_or_else(|| w::rd_u64(h, va + 0x78).unwrap_or(0));
    let mut out = Vec::new();
    for it in list_items(h, lp, 32) {
        let it = it as usize;
        // 实机元素长这样：`+0x10 = 「aceffect_enemy_7」（effectId 字符串）/ +0x18 = 0xE6`（2026-11-25 实测）；
        // dump 说 effectId 在 0x18 —— 两个都试，取第一个像样的
        let id = read_str(h, w::rd_u64(h, it + 0x10).unwrap_or(0))
            .filter(|t| plausible_id(t))
            .or_else(|| {
                read_str(h, w::rd_u64(h, it + 0x18).unwrap_or(0)).filter(|t| plausible_id(t))
            });
        if let Some(id) = id {
            out.push(id);
        }
    }
    out
}

/// `specialPreparation@0x38` → 机变（选卡）现场：候选 / 价格 / 轮到谁 / 截止时刻。
#[cfg(target_os = "windows")]
fn sp_prep_of_status(h: w::Handle, va: usize) -> Option<LiveSpPrep> {
    // `specialPreparation`：按类名找（dump 说 0x38）
    let sp = status_field_by_class(h, va, "AutoChessBattleSpPreparationInfo")
        .or_else(|| {
            let p = w::rd_u64(h, va + 0x38).unwrap_or(0) as usize;
            let ok = p != 0
                && w::rd_u64(h, p)
                    .and_then(|k| w::class_name(h, k))
                    .is_some_and(|n| n == "AutoChessBattleSpPreparationInfo");
            ok.then_some(p)
        })
        .unwrap_or(0);
    if sp == 0 {
        return None;
    }
    let mut out = LiveSpPrep {
        sp_id: read_str(h, w::rd_u64(h, sp + 0x20).unwrap_or(0)).filter(|s| plausible_id(s)),
        curr: w::rd_i32(h, sp + 0x30).unwrap_or(-1),
        fin_ts: w::rd_i64(h, sp + 0x28).unwrap_or(0),
        options: Vec::new(),
        picks: Vec::new(),
        coop: w::rd_i32(h, sp + 0x34).unwrap_or(0) != 0,
    };
    for it in list_items(h, w::rd_u64(h, sp + 0x10).unwrap_or(0), 16) {
        let it = it as usize;
        let Some(unit_id) = read_str(h, w::rd_u64(h, it + 0x10).unwrap_or(0)) else { continue };
        if !plausible_id(&unit_id) {
            continue;
        }
        out.options.push(LiveSpOption {
            unit_id,
            slot_id: w::rd_i32(h, it + 0x18).unwrap_or(-1),
            price: w::rd_i32(h, it + 0x1C).unwrap_or(-1),
        });
    }
    // **谁选了第几张**（`playersQueue@0x18`，元素 `{uidIndex@0x10, choice@0x14}`）
    out.picks = sp_picks_of_list(h, w::rd_u64(h, sp + 0x18).unwrap_or(0), &out.options);
    // 对象在、但候选 / spId / picks 全没有 = 不在选卡阶段（服务端把这个字段留成空壳）
    if out.options.is_empty() && out.sp_id.is_none() && out.picks.is_empty() {
        return None;
    }
    Some(out)
}

/// 客户端那份：`AutoChessBattleSceneData +0x40 (spPrepareStateData)` → `SpPrepareStateData.data@0x10`
/// → `NChooseOneStateData`（`choiceId@0x10 options@0x18 playerQueue@0x20 stateEndTime@0x28
/// currQueueIndex@0x30 isCoopSelection@0x34`）。
///
/// 为什么要这条兜底：服务端那份 `specialPreparation@0x38` 在实机里常常是**空壳**（2026-11-25 起的观察），
/// 而客户端模块是「按玩家点读」那条链上的东西，对局里一直在。两边都试，谁有内容用谁。
#[cfg(target_os = "windows")]
fn sp_prep_of_chain(h: w::Handle, sd: usize) -> Option<LiveSpPrep> {
    let modu = module_data(h, sd, 0x40)?;
    let ncho = w::rd_u64(h, modu + 0x10).unwrap_or(0) as usize;
    if ncho == 0 {
        return None;
    }
    if w::rd_u64(h, ncho)
        .and_then(|k| w::class_name(h, k))
        .as_deref()
        != Some("NChooseOneStateData")
    {
        return None;
    }
    let mut out = LiveSpPrep {
        sp_id: read_str(h, w::rd_u64(h, ncho + 0x10).unwrap_or(0)).filter(|s| plausible_id(s)),
        curr: w::rd_i32(h, ncho + 0x30).unwrap_or(-1),
        fin_ts: w::rd_i64(h, ncho + 0x28).unwrap_or(0),
        options: Vec::new(),
        picks: Vec::new(),
        coop: w::rd_i32(h, ncho + 0x34).unwrap_or(0) != 0,
    };
    for it in list_items(h, w::rd_u64(h, ncho + 0x18).unwrap_or(0), 16) {
        let it = it as usize;
        let Some(unit_id) = read_str(h, w::rd_u64(h, it + 0x10).unwrap_or(0)) else { continue };
        if !plausible_id(&unit_id) {
            continue;
        }
        out.options.push(LiveSpOption {
            unit_id,
            slot_id: w::rd_i32(h, it + 0x18).unwrap_or(-1),
            price: w::rd_i32(h, it + 0x1C).unwrap_or(-1),
        });
    }
    out.picks = sp_picks_of_list(h, w::rd_u64(h, ncho + 0x20).unwrap_or(0), &out.options);
    if out.options.is_empty() && out.sp_id.is_none() && out.picks.is_empty() {
        return None;
    }
    Some(out)
}

/// `List<{uidIndex@0x10, choice@0x14}>` → 谁选了第几张（顺手把下标换成卡 id）。
#[cfg(target_os = "windows")]
fn sp_picks_of_list(h: w::Handle, lp: u64, options: &[LiveSpOption]) -> Vec<LiveSpPick> {
    let mut out = Vec::new();
    for it in list_items(h, lp, 8) {
        let it = it as usize;
        let uid = w::rd_i32(h, it + 0x10).unwrap_or(0);
        if !(1..=4).contains(&uid) {
            continue;
        }
        let choice = w::rd_i32(h, it + 0x14).unwrap_or(-1);
        let hit = usize::try_from(choice).ok().and_then(|i| options.get(i));
        out.push(LiveSpPick {
            uid,
            choice,
            unit_id: hit.map(|o| o.unit_id.clone()),
            slot_id: hit.map(|o| o.slot_id).unwrap_or(-1),
        });
    }
    out.sort_by_key(|p| p.uid);
    out.dedup_by_key(|p| p.uid);
    out
}

/// 在 `AutoChessBattleSceneStatus` 上**按类名**找某个字段的值（指针）。
///
/// 为什么不能照 dump 的偏移读：2026-11-25 18:2x 实机（R3 特训备战）实测发现
/// `+0x40` / `+0x50` 读出来都是 `List`1`（dump 说那两格是 `preparationStatus` / `selfBattleInfo`），
/// 结果悬赏 / 自战那一整段全读不到。所以改成：**在 0x38~0x80 上逐个槽看指向对象的类名**，
/// 命中就认 —— 偏移漂了也不怕，类名不对就当没有（宁可空着）。
#[cfg(target_os = "windows")]
fn status_field_by_class(h: w::Handle, va: usize, needle: &str) -> Option<usize> {
    for off in [0x38usize, 0x40, 0x48, 0x50, 0x58, 0x60, 0x68, 0x70, 0x78] {
        let p = w::rd_u64(h, va + off).unwrap_or(0);
        if p == 0 {
            continue;
        }
        let name = w::rd_u64(h, p as usize)
            .and_then(|k| w::class_name(h, k))
            .unwrap_or_default();
        if name == needle {
            return Some(p as usize);
        }
    }
    None
}

/// 同上，但找的是 `List<T>`：判**第一个元素**的类名（空表就当没有）。
#[cfg(target_os = "windows")]
fn status_list_by_elem_class(h: w::Handle, va: usize, elem: &str) -> Option<usize> {
    for off in [0x68usize, 0x70, 0x78, 0x38, 0x40, 0x48, 0x50, 0x58, 0x60] {
        let p = w::rd_u64(h, va + off).unwrap_or(0);
        if p == 0 {
            continue;
        }
        let Some(first) = list_items(h, p, 1).first().copied() else { continue };
        let name = w::rd_u64(h, first as usize)
            .and_then(|k| w::class_name(h, k))
            .unwrap_or_default();
        if name == elem {
            return Some(p as usize);
        }
    }
    None
}

/// 本局**战场 / 关卡**：`AutoChessDataCenter.battleData` → `AutoChessBattleDataModel`
/// → 它挂着的 `LevelData { levelId@0x18, mapId@0x20 }`。
///
/// 用户 2026-11-25 点醒的那句话是对的：「服务端下发的对象中也没有吗，实机本局信息也是有图的，
/// 数据肯定有，是你没找到。」—— 我之前只翻了 `SceneGameData`（6 个字段）和
/// `AutoChessBattleSceneStatus`（15 个），那两处确实没有地图字段；**答案在 `AutoChessBattleDataModel`
/// 的 `LevelData` 上**：`levelId` 直接就是 `Activities/ACT3AUTOCHESS/level_act3autochess_m03`
/// 这种（= 本局是哪张地形板）。
///
/// ⚠️ 偏移是**实机核过的**（在一份 R3 堆转储上按类名走链）：
///
/// | 字段 | dump | 实机 |
/// |---|---|---|
/// | `AutoChessDataCenter.battleData` | `0xD8` | **`0xE8`**（+0x10） |
/// | `AutoChessBattleDataModel.<levelData>` | `0x48` | **`0x60`**（+0x18） |
///
/// 同一个对象 `+0x90` 处还挂着**第二个** `LevelData`，`levelId` 是
/// `Activities/ACT3AUTOCHESS/level_autochess_enemy_data`（敌人数据关，不是地图）——
/// 所以要按 `levelId` 内容把那个排掉。
#[cfg(target_os = "windows")]
fn read_battle_level(h: w::Handle, center: usize) -> Option<(String, String)> {
    for off in [0xE8usize, 0xD8] {
        let model = w::rd_u64(h, center + off).unwrap_or(0);
        if model == 0 {
            continue;
        }
        let name = w::rd_u64(h, model as usize)
            .and_then(|k| w::class_name(h, k))
            .unwrap_or_default();
        if !name.contains("AutoChessBattleDataModel") {
            continue;
        }
        for loff in [0x60usize, 0x48] {
            let level = w::rd_u64(h, model as usize + loff).unwrap_or(0);
            if level == 0 {
                continue;
            }
            let lname = w::rd_u64(h, level as usize)
                .and_then(|k| w::class_name(h, k))
                .unwrap_or_default();
            if !lname.contains("LevelData") {
                continue;
            }
            let level_id =
                read_str(h, w::rd_u64(h, level as usize + 0x18).unwrap_or(0)).unwrap_or_default();
            let map_id =
                read_str(h, w::rd_u64(h, level as usize + 0x20).unwrap_or(0)).unwrap_or_default();
            // 敌人数据关（`level_autochess_enemy_data`）不是地图，排掉
            if level_id.contains("enemy_data") || map_id.contains("enemy_data") {
                continue;
            }
            if looks_like_level_id(&level_id) || looks_like_level_id(&map_id) {
                return Some((level_id, map_id));
            }
        }
    }
    None
}

/// 关卡 id 像不像话：非空、≤96 字节、全是可打印 ASCII。
///
/// ⚠️ **不能复用 `plausible_id`**（那个只认字母数字 / `_` / `-`）：实机的
/// `LevelData.levelId` 是 `Activities/ACT3AUTOCHESS/level_act3autochess_m12` 这种**带 `/` 的路径**，
/// 用 `plausible_id` 会被判成乱码 —— 2026-11-25 18:2x 实机就是这么踩的（值是对的，HUD 却没显示）。
#[cfg(target_os = "windows")]
fn looks_like_level_id(s: &str) -> bool {
    let t = s.trim();
    !t.is_empty() && t.len() <= 96 && t.bytes().all(|b| b.is_ascii_graphic())
}

/// 从 `LevelData.mapId` / `levelId` 里认出「第几张战场」：`m03` / `level_act3autochess_m03` /
/// `m03-1` 都收 → `"03"`。认不出（比如 `mapId` 是别的形状）返回 `None`，交给堆计数兜底。
#[cfg(target_os = "windows")]
fn battlefield_of_ids(level_id: &str, map_id: &str) -> Option<String> {
    for s in [map_id, level_id] {
        let bytes = s.trim().as_bytes();
        // 整串找 `_mNN`：`Activities/ACT3AUTOCHESS/level_act3autochess_m03`、
        // `level_act3autochess_m03`、`m03-1` 都能认出来
        for i in 0..bytes.len().saturating_sub(3) {
            let sep = bytes[i] == b'_' || bytes[i] == b'/';
            let m = bytes[i + 1] == b'm' || bytes[i + 1] == b'M';
            if sep && m && bytes[i + 2].is_ascii_digit() && bytes[i + 3].is_ascii_digit() {
                let id = format!("{}{}", bytes[i + 2] as char, bytes[i + 3] as char);
                if ("01"..="12").contains(&id.as_str()) {
                    return Some(id);
                }
            }
        }
        // 不带分隔的 `m03`（`mapId` 可能就是这三个字符）
        if bytes.len() >= 3
            && (bytes[0] == b'm' || bytes[0] == b'M')
            && bytes[1].is_ascii_digit()
            && bytes[2].is_ascii_digit()
        {
            let id = format!("{}{}", bytes[1] as char, bytes[2] as char);
            if ("01"..="12").contains(&id.as_str()) {
                return Some(id);
            }
        }
    }
    None
}

/// 本回合的自战排期 + 悬赏（ADR-0048 §9）。
///
/// 优先级：**服务端整份状态**（`selfBattleInfo` 带 `instIdList`，最权威）→ **链上模块**
/// （`AutoChessBattleSceneData +0x48`，同一份数据的客户端副本，对局里一直在）。
/// 两边都没有就返回 `None`，前端退回档位表 —— 「读不到」和「0 只」必须能分开。
#[cfg(target_os = "windows")]
fn read_bounty(
    h: w::Handle,
    status: Option<usize>,
    sd: Option<usize>,
    self_index: i32,
) -> Option<LiveBounty> {
    let mut out = LiveBounty::default();
    if let Some(a) = status {
        if let Some((v, map)) = bounty_enemies_of_status(h, a) {
            if !map.is_empty() {
                out.inst_enemy = map;
            }
            if !v.is_empty() {
                out.enemies = v;
                out.src = "status".into();
                out.addr = format!("0x{a:X}");
            }
        }
    }
    // **链上那份要合并，不能只在服务端为空时才读**（2026-12-02 R4 实机）：
    // 服务端的 `selfBattleInfo.enemyInfos` 会**晚一拍**（R4 那拍还是 R3 的 36 条），
    // 而链上 `SelfBattleData` 已经是本回合的（R4 首条 inst=273 / 共 9 条）。
    // 自战漏怪的 `337` 只带实例号，名字全靠这张表；只信服务端 → 本回合漏的实例查不到，
    // 界面上就是「未识别」。实例号整场唯一，两份**合并**最稳（同号以链上为准，
    // 因为链上这份跟着客户端当前回合走）。
    if let Some(sd) = sd {
        if let Some((v, map)) = bounty_enemies_of_chain(h, sd, self_index) {
            for (inst, enemy) in map {
                if inst > 0 && !enemy.is_empty() {
                    out.inst_enemy.insert(inst, enemy);
                }
            }
            if out.enemies.is_empty() && !v.is_empty() {
                out.enemies = v;
                out.src = "chain".into();
                out.addr = format!("0x{sd:X}");
            }
        }
    }
    if let Some(a) = status {
        if let Some(v) = bounty_extra_of_status(h, a, self_index) {
            out.extra_known = true;
            out.extra = v;
        }
        // 每人一条的 `effectEnemies`：谁这一回合因悬赏多了哪些怪（= 谁选了哪个悬赏，**反推**）
        out.players = bounty_players_of_status(h, a);
        out.effects = bounty_effects_of_status(h, a);
        // 机变现场：**服务端那份 → 客户端模块** 依次试（前者常常是空壳，后者在链上）
        out.sp = sp_prep_of_status(h, a).or_else(|| sd.and_then(|s| sp_prep_of_chain(h, s)));
    }
    out.enemies
        .sort_by(|x, y| x.action.cmp(&y.action).then_with(|| x.enemy_id.cmp(&y.enemy_id)));
    out.total = out.enemies.iter().map(|e| e.count).sum();
    out.extra_total = out.extra.iter().map(|e| e.count).sum();
    // 只有「读到了悬赏额外怪这一份」时，空表本身也是答案（本回合没加），照样给出去；
    // 什么都没读到的局（准备阶段 / 不在对局）仍然是 `None`。
    if !out.extra_known
        && out.enemies.is_empty()
        && out.extra.is_empty()
        && out.effects.is_empty()
        && out.sp.is_none()
    {
        return None;
    }
    Some(out)
}

/// 读 `SceneGameData`（**准备阶段就有**，ADR-0045）：
/// `modeId@0x10 bossId@0x18 hiddenBossId@0x20 stageSeed@0x28 selfIndex@0x2C bannedBonds@0x30`。
#[cfg(target_os = "windows")]
/// 本地时区的「2026-11-24 18:27:11」（文件名里把 `:` 换成 `-`）。
#[cfg(target_os = "windows")]
fn local_time_text() -> String {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    let mut st: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut st) };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
    )
}

/// 这一台机器上**已经落过盘**的全部 `stageSeed`（来自 `matches/saved-seeds.tsv`）。
///
/// 用来挡「上一局结算后对象还没死、再点启动又把它当本局采用」这种脏数据（2026-11-26 实机）——
/// 判据必须是**磁盘上的账**，不能只看内存里的 `DONE_SEED`：App 重启后 `DONE_SEED` 是 0，
/// 而 `saved-seeds.tsv` 还在。
#[cfg(target_os = "windows")]
fn saved_match_identity(app: &tauri::AppHandle) -> Vec<i32> {
    use tauri::Manager as _;
    let Some(dir) = app.path().app_data_dir().ok().map(|d| d.join("matches")) else {
        return Vec::new();
    };
    let Ok(text) = std::fs::read_to_string(dir.join("saved-seeds.tsv")) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in text.lines() {
        let k = line.split('\t').next().unwrap_or("").trim();
        if let Ok(s) = k.parse::<i32>() {
            if s != 0 {
                out.push(s);
            }
        }
    }
    out
}

/// `matches/saved-seeds.tsv`：**这一局（`stageSeed`）已经落过盘了**。
///
/// 为什么需要它：`RecBook` 是**内存**里的，App 在结算前后重启就会丢 —— 再点「启动」时
/// `session.saved` 是 `None`，于是同一局会**再写一份**（文件名带时间戳，不会覆盖，`matches/` 里就出现两份）。
/// 对局记录本身是对的，但「一局一份」这条口径就破了。
///
/// 格式：一行 `seed<TAB>路径`，只追加；读的时候整份读（几十行，无所谓）。
#[cfg(target_os = "windows")]
fn saved_seed_lookup(dir: &std::path::Path, seed: i32) -> Option<String> {
    if seed == 0 {
        return None;
    }
    let text = std::fs::read_to_string(dir.join("saved-seeds.tsv")).ok()?;
    for line in text.lines() {
        let mut it = line.split('\t');
        let (Some(k), Some(p)) = (it.next(), it.next()) else { continue };
        if k.trim().parse::<i32>().ok() == Some(seed) && !p.trim().is_empty() {
            return Some(p.trim().to_string());
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn saved_seed_remember(dir: &std::path::Path, seed: i32, path: &str) {
    use std::io::Write as _;
    if seed == 0 {
        return;
    }
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("saved-seeds.tsv"))
    {
        let _ = writeln!(f, "{seed}\t{path}");
    }
}

/// 游戏数据目录下的 `matches`（adapter：不归 `settlement` 模块管）。
#[cfg(target_os = "windows")]
fn matches_dir(app: &tauri::AppHandle) -> Option<std::path::PathBuf> {
    use tauri::Manager;
    app.path().app_data_dir().ok().map(|d| d.join("matches"))
}

/// 从 `config.json` 读前端拥有的 `hudRun`（ADR-0050 §5：不做第二份存储）。
#[cfg(target_os = "windows")]
fn load_hud_run(app: &tauri::AppHandle) -> serde_json::Value {
    use tauri::Manager;
    app.path()
        .app_data_dir()
        .ok()
        .map(|d| d.join("config.json"))
        .filter(|p| p.exists())
        .map(|p| crate::config::Config::load(&p).hud_run)
        .unwrap_or(serde_json::Value::Null)
}

/// 写一份已经判定好的对局文件（ADR-0214 / ADR-0234）：目录、紧凑 gzip JSON、`saved-seeds.tsv`。
///
/// 写前再查一次磁盘索引（最后一道保险）：同一个 seed 已有文件就返回旧路径，不再写第二份。
#[cfg(target_os = "windows")]
fn write_match_plan(
    app: &tauri::AppHandle,
    plan: &crate::settlement::SavePlan,
) -> Option<String> {
    let dir = matches_dir(app)?;
    if std::fs::create_dir_all(&dir).is_err() {
        return None;
    }
    if let Some(existing) = saved_seed_lookup(&dir, plan.stage_seed) {
        return Some(existing);
    }
    let path = dir.join(&plan.file_name);
    let bytes = crate::matchfile::encode_match_document(&plan.document).ok()?;
    std::fs::write(&path, bytes).ok()?;
    let out = path.to_string_lossy().to_string();
    saved_seed_remember(&dir, plan.stage_seed, &out);
    Some(out)
}

/// 空局不落盘日志（限流：同一个 `startedAt` 只写一行）。
#[cfg(target_os = "windows")]
fn log_empty_settle(app: &tauri::AppHandle, started_at: i64, ended_at: i64, reason: &str) {
    if LAST_EMPTY_SETTLE.swap(started_at, Ordering::SeqCst) != started_at {
        crate::log_line(
            app,
            &format!(
                "记录是空的（startedAt={started_at} endedAt={ended_at} reason={reason}）→ 不落盘"
            ),
        );
    }
}

fn read_scene(h: w::Handle, va: usize) -> Option<LiveScene> {
    let banned: Vec<String> = list_items(h, w::rd_u64(h, va + 0x30).unwrap_or(0), 64)
        .into_iter()
        .filter_map(|s| read_str(h, s))
        .collect();
    Some(LiveScene {
        mode_id: read_str(h, w::rd_u64(h, va + 0x10).unwrap_or(0)),
        boss_id: read_str(h, w::rd_u64(h, va + 0x18).unwrap_or(0)),
        hidden_boss_id: read_str(h, w::rd_u64(h, va + 0x20).unwrap_or(0)),
        stage_seed: w::rd_i32(h, va + 0x28).unwrap_or(0),
        self_index: w::rd_i32(h, va + 0x2C).unwrap_or(0),
        banned_bonds: banned,
        addr: format!("0x{va:X}"),
    })
}

// ---------------------------------------------------------------------------
// 指针链（ADR-0054）：`AutoChessBattleSceneData` 是本局的根，状态 / 场景 / 排期 /
// 玩家全在它下挂的 module 里（每个 module 的 `data@0x18`）。
//
//   sd+0x10 sceneGameData     → +0x18 SceneGameData（modeId / bossId / selfIndex / bannedBonds）
//   sd+0x20 roundEnemyData    → +0x18 SceneRoundEnemyData（`roundEnemies@0x10` = List<RoundEnemy>）
//   sd+0x28 sceneStateData    → +0x18 SceneStateData（state@0x10 / round@0x14 / forceEndTime@0x18）
//   sd+0x30 playerRunTimeData → +0x18 ScenePlayerRunTimeData（`data@0x10` = Dictionary<int, …>）
//   sd+0x50 helpBattleData    → +0x18 HelpBattleData（`escapedEnemyInfos@0x18`）
//
// 字段偏移随客户端构建变化；取证细节在私有取证仓。
// 与生产代码原本就在用的 `playerRunTimeData@0x30 → +0x18 → +0x10` 一致。
// 这样**一拍十几个点读**就有全部数据：不扫堆、也不会拿到上一局的表。
// ---------------------------------------------------------------------------

/// 一局对局的链式读数。
#[cfg(target_os = "windows")]
#[derive(Default)]
struct Chain {
    state: i32,
    round: i32,
    force_end: i64,
    scene: Option<LiveScene>,
    rounds: BTreeMap<u32, Vec<LiveRound>>,
    players: Vec<LivePlayer>,
    escaped: i32,
    /// 联防漏怪明细（客户端 `HelpBattleData.escapedEnemyInfos`，`round` 恒 0，由调用方补）
    escapes: Vec<RecEscape>,
    /// 客户端条目认不出归属时的一行现场（`None` = 都认出来了）；调用方只写一次日志
    escapes_note: Option<String>,
    /// 玩家布阵字典（`ScenePlayerRunTimeData.data@0x10`；每拍重新取，不会用到上一局的）
    runtime_dict: Option<usize>,
}

/// **临时诊断**（ADR-0055）：扫一遍堆找 `AutoChessDataCenter`，把本局信息打出来 ——
/// 用来回答「确认本局信息 / 选策略那一屏到底能不能读到」。找不到时把看见的候选类名列出来。
#[cfg(target_os = "windows")]
pub fn dump_data_center() -> String {
    use std::fmt::Write as _;
    let Some(pid) = w::find_pid(GAME_EXE) else {
        return "没找到 Arknights.exe".into();
    };
    let Some(proc) = w::open(pid) else {
        return "打不开进程（要提权）".into();
    };
    let h = proc.handle;
    let t0 = std::time::Instant::now();
    let regions = w::regions(h);
    let mut strings: Vec<u64> = for_each_chunk(h, &regions, strings_in);
    strings.sort_unstable();
    strings.dedup();
    let set: std::collections::HashSet<u64> = strings.iter().copied().collect();
    let (lo, hi) = (strings.first().copied().unwrap_or(0), strings.last().copied().unwrap_or(0));
    let hits = for_each_chunk(h, &regions, |hh, part| hits_in(hh, part, &set, lo, hi));
    let mut out = String::new();
    let _ = writeln!(
        out,
        "扫了 {} 个区段 / {} 个字符串 / {} 个候选槽，耗时 {} ms",
        regions.len(),
        strings.len(),
        hits.len(),
        t0.elapsed().as_millis()
    );
    // 列出**所有**候选（不只取「盟约最多」那一个）：换局瞬间可能同时存在新旧两份，
    // 只挑一份就会一直读到旧的（2026-11-25 02:49 实测：用户已进新一局，读到的还是上一局）。
    let mut seen_cls: std::collections::HashMap<u64, Option<String>> = std::collections::HashMap::new();
    let mut cands: Vec<(usize, u64, LiveScene, bool)> = Vec::new();
    for &p in hits.iter().take(400_000) {
        let Some(obj) = p.checked_sub(0x50) else { continue };
        let Some(cls) = w::rd_u64(h, obj) else { continue };
        let name = seen_cls.entry(cls).or_insert_with(|| w::class_name(h, cls));
        let Some(name) = name.as_deref() else { continue };
        if !name.contains("AutoChessDataCenter") {
            continue;
        }
        let Some(sc) = read_center_scene(h, obj) else { continue };
        if cands.iter().any(|(a, _, _, _)| *a == obj) {
            continue;
        }
        let fresh = center_fresh(h, obj);
        let _ = writeln!(
            out,
            "候选 0x{obj:X} 类={name} fresh={fresh} mode={} boss={} hidden={} 盟约 {} 条 seed={} act={}",
            sc.mode_id.clone().unwrap_or_default(),
            sc.boss_id.clone().unwrap_or_default(),
            sc.hidden_boss_id.clone().unwrap_or_default(),
            sc.banned_bonds.len(),
            sc.stage_seed,
            read_str(h, w::rd_u64(h, obj + 0x10).unwrap_or(0)).unwrap_or_default(),
        );
        cands.push((obj, cls, sc, fresh));
    }
    if cands.is_empty() {
        let _ = writeln!(out, "**没有 AutoChessDataCenter**");
    } else {
        let _ = writeln!(
            out,
            "共 {} 个候选，其中 fresh 的 {} 个",
            cands.len(),
            cands.iter().filter(|c| c.3).count()
        );
    }
    // 选中的那一个（fresh 优先、盟约多优先）打原始字
    cands.sort_by(|a, b| {
        b.3.cmp(&a.3)
            .then_with(|| b.2.banned_bonds.len().cmp(&a.2.banned_bonds.len()))
    });
    if let Some((addr0, cls0, sc0, fresh0)) = cands.first() {
        let addr = *addr0;
        let _ = writeln!(out, "\n== 选中的一份 0x{addr:X}（类 0x{cls0:X}）fresh={fresh0}");
        let _ = writeln!(out, "  modeId      {}", sc0.mode_id.clone().unwrap_or_default());
        let _ = writeln!(out, "  bossId      {}", sc0.boss_id.clone().unwrap_or_default());
        let _ = writeln!(out, "  hiddenBoss  {}", sc0.hidden_boss_id.clone().unwrap_or_default());
        let _ = writeln!(out, "  seed        {}", sc0.stage_seed);
        let _ = writeln!(
            out,
            "  禁用盟约 {} 条：{}",
            sc0.banned_bonds.len(),
            sc0.banned_bonds.join(" / ")
        );
        let fe = w::rd_i64(h, addr + 0x70).unwrap_or(0);
        let _ = writeln!(out, "  forceEndTime@0x70 {fe}");
        let _ = writeln!(out, "  —— 原始字（0x10~0xA8）——");
        for off in (0x10..=0xA8usize).step_by(8) {
            let raw = w::rd_u64(h, addr + off).unwrap_or(0);
            let lo = w::rd_i32(h, addr + off).unwrap_or(0);
            let hi = w::rd_i32(h, addr + off + 4).unwrap_or(0);
            let s = if (0x1_0000..0x8000_0000_0000).contains(&raw) && raw & 7 == 0 {
                read_str(h, raw).map(|v| format!(" 「{v}」")).unwrap_or_default()
            } else {
                String::new()
            };
            let _ = writeln!(out, "  +{off:#04x} 0x{raw:016X}  i32 {lo:>12} / {hi:>12}{s}");
        }
    }
    out
}

/// **临时诊断**（ADR-0056 / 0047§7 / 0048 / 0055 / 0057 一次性体检）：
/// 一条命令把「下一局要实测的五件事」全打出来 ——
///   ① 排期有没有混类型（含当前回合与权威行是否一致）
///   ② 装备归属（`CharChess.equipSlots`：装上的 / 备战区）
///   ③ 道具棋子（记录板那一格的名字与 carrier，图标是前端渲染，靠截图看）
///   ④ 自战计数（`SelfBattleRoundStatus` 的原始字，0/0 时用来校准）
///   ⑤ 本局 3 类特训（按排期投票，排除特异）
#[cfg(target_os = "windows")]
pub fn dump_live_check() -> String {
    use std::collections::{BTreeMap, BTreeSet};
    use std::fmt::Write as _;
    let mut out = String::new();
    let Some(pid) = w::find_pid(GAME_EXE) else {
        return "没找到 Arknights.exe".into();
    };
    let Some(proc) = w::open(pid) else {
        return "打不开进程（要提权）".into();
    };
    let h = proc.handle;
    let Some(c) = cache_get() else {
        return "还没有缓存（先在 HUD 上按「启动」扫一次）".into();
    };
    let _ = writeln!(
        out,
        "缓存：sd={:?} scene={:?} status={:?} center={:?}",
        c.sd.map(|v| format!("0x{v:X}")),
        c.scene_addr.map(|v| format!("0x{v:X}")),
        c.status_addr.map(|v| format!("0x{v:X}")),
        c.center_addr.map(|v| format!("0x{v:X}")),
    );

    // ---------- 链 / 权威行 / 快照 ----------
    let chain = c.sd.and_then(|sd| {
        if w::rd_u64(h, sd) == Some(c.sd_class) {
            read_chain(h, sd)
        } else {
            None
        }
    });
    let cur_round = match (&chain, c.status_addr) {
        (Some(ch), _) => ch.round,
        (None, Some(a)) => w::rd_i32(h, a + 0x18).unwrap_or(0),
        _ => 0,
    };
    // 服务端批次按行自己的 `round` 归位，只收当前回合的行（ADR-0090）
    let status_rounds: BTreeMap<u32, Vec<LiveRound>> = c
        .status_addr
        .map(|a| read_status_round_enemies(h, a))
        .unwrap_or_default();
    let mut auth: Vec<LiveRound> = auth_rows_of_round(&status_rounds, cur_round);
    if auth.is_empty() {
        if let Some(ch) = &chain {
            if let Some(rows) = ch.rounds.get(&(cur_round.max(0) as u32)) {
                auth = rows.clone();
            }
        }
    }
    let snap = snapshot_now().rounds;

    // ---------- ① 排期：混类型检查 ----------
    let _ = writeln!(
        out,
        "\n== ① 排期（快照 {} 回合 · 权威行 {} 条 @R{}）",
        snap.len(),
        auth.len(),
        cur_round
    );
    let mut mixed = 0;
    for (r, rows) in &snap {
        let kinds: BTreeSet<i32> = rows.iter().map(|x| x.kind).collect();
        if kinds.len() > 1 {
            mixed += 1;
        }
        let body: Vec<String> = rows
            .iter()
            .map(|x| format!("{}×{}({}/a{})", x.key, x.count, type_name_live(x.kind), x.action))
            .collect();
        let names: Vec<&str> = kinds.iter().map(|k| type_name_live(*k)).collect();
        let _ = writeln!(out, "  R{r:<2} types={names:?} {}", body.join(" "));
    }
    let _ = writeln!(out, "  混类型的回合数：{mixed}（应为 0）");
    if !auth.is_empty() {
        let auth_txt: Vec<String> = auth
            .iter()
            .map(|x| format!("{}×{}(t{},a{})", x.key, x.count, x.kind, x.action))
            .collect();
        let _ = writeln!(out, "  权威行 R{cur_round}：{}", auth_txt.join(" "));
        let same = snap
            .get(&(cur_round.max(0) as u32))
            .map(|rows| {
                let mut a = rows.clone();
                let mut b = auth.clone();
                let key = |x: &LiveRound| (x.kind, x.action, x.key.clone());
                a.sort_by_key(key);
                b.sort_by_key(key);
                a == b
            })
            .unwrap_or(false);
        let _ = writeln!(out, "  当前回合 == 权威行：{same}");
    }

    // ---------- ⑤ 本局 3 类（按只数投票，特异不参与） ----------
    let mut tally: BTreeMap<i32, i32> = BTreeMap::new();
    let mut per_round: BTreeMap<u32, BTreeMap<i32, i32>> = BTreeMap::new();
    for (r, rows) in &snap {
        for row in rows {
            *tally.entry(row.kind).or_insert(0) += row.count.max(0);
            *per_round
                .entry(*r)
                .or_default()
                .entry(row.kind)
                .or_insert(0) += row.count.max(0);
        }
    }
    let mut ranked: Vec<(i32, i32)> = tally.iter().map(|(k, v)| (*k, *v)).collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let named: Vec<(String, i32)> = ranked
        .iter()
        .take(6)
        .map(|(k, v)| (type_name_live(*k).to_string(), *v))
        .collect();
    let _ = writeln!(out, "\n== ⑤ 类型分布（按只数）：{named:?}");
    // 「本局 3 类」= 排期里出现过的类型**去掉 SPECIAL**（`typeIdentifier = 1`）后的三个；
    // 特异固定占 6 个回合（2026-11-25 实机：15 = 特异 6 + 3 类各 3），和 HUD 的投票口径一致。
    let kinds_sorted: Vec<i32> = ranked
        .iter()
        .map(|(k, _)| *k)
        .filter(|k| *k != 1)
        .collect();
    for (r, m) in &per_round {
        let _ = writeln!(out, "  R{r:<2} {:?}", m);
    }
    let three: Vec<&str> = kinds_sorted.iter().take(3).map(|k| type_name_live(*k)).collect();
    let _ = writeln!(out, "  本局 3 类（排除特异）：{three:?}");

    // ---------- ② 装备归属 ----------
    let _ = writeln!(out, "\n== ② 装备归属（CharChess.equipSlots）");
    let mut printed = 0;
    if let Some(d) = c.runtime_dict {
        for (k, v) in dict_pairs(h, d, 8) {
            let pbd = w::rd_u64(h, v as usize + 0x28).unwrap_or(0) as usize;
            if pbd == 0 {
                continue;
            }
            let (chess, _bonds) = read_player_battle(h, pbd);
            let ops: Vec<&RecChess> = chess.iter().filter(|x| x.kind == 0).collect();
            let items: Vec<&RecChess> = chess.iter().filter(|x| x.kind != 0).collect();
            let _ = writeln!(
                out,
                "  玩家{k}：干员 {} / 装备 {}（装上 {}）",
                ops.len(),
                items.len(),
                items.iter().filter(|x| x.carrier > 0).count()
            );
            for it in items.iter().take(8) {
                let _ = writeln!(
                    out,
                    "    {} inst={} kind={} carrier={} carrierId={}",
                    it.id, it.inst, it.kind, it.carrier, it.carrier_id
                );
            }
            printed += 1;
        }
    }
    if printed == 0 {
        let _ = writeln!(out, "  （没有布阵字典 / 还没读到）");
    }

    // ---------- ④ 自战计数 ----------
    let _ = writeln!(out, "\n== ④ 自战（DataCenter.battleStatus → selfBattleStatus）");
    if let Some(center) = c.center_addr {
        let seed_match = c
            .scene_addr
            .and_then(|a| read_scene(h, a))
            .map(|sc| w::rd_i32(h, center + 0x98).unwrap_or(0) == sc.stage_seed)
            .unwrap_or(false);
        let _ = writeln!(out, "  DataCenter 0x{center:X}（seed 与本局一致：{seed_match}）");
        // 实机（2026-11-25 05:1x）：dump 写的 `battleStatus@0xE0` 在客户端上其实是 `lockModel`
        // —— 这一段的字段整体后移了 0x10。先把 0xC8~0x118 每个槽的类名打出来，按名字认。
        let _ = writeln!(out, "  —— DataCenter 0xC8~0x118 的槽（指针 → 类名）——");
        for off in (0xC8..=0x118usize).step_by(8) {
            let v = w::rd_u64(h, center + off).unwrap_or(0);
            let nm = if (0x1_0000..0x8000_0000_0000).contains(&v) && v & 7 == 0 {
                w::rd_u64(h, v as usize).and_then(|k| w::class_name(h, k)).unwrap_or_default()
            } else {
                String::new()
            };
            let _ = writeln!(out, "    +{off:#05x} 0x{v:012X} {nm}");
        }
        let model = battle_status_model(h, center).unwrap_or(0);
        let mname = w::rd_u64(h, model).and_then(|k| w::class_name(h, k)).unwrap_or_default();
        let _ = writeln!(out, "  battleStatus（试 0xF0 / 0xE0）= 0x{model:X}（{mname}）");
        if model != 0 {
            // 模型的字段偏移同样与 dump 不同（实测 +0x30 不是指针）—— 先把 0x10~0x60 的类名打出来
            let _ = writeln!(out, "  —— battleStatusModel 0x10~0x60 的槽（指针 → 类名）——");
            for off in (0x10..=0x60usize).step_by(8) {
                let v = w::rd_u64(h, model + off).unwrap_or(0);
                let nm = if (0x1_0000..0x8000_0000_0000).contains(&v) && v & 7 == 0 {
                    w::rd_u64(h, v as usize)
                        .and_then(|k| w::class_name(h, k))
                        .unwrap_or_default()
                } else {
                    String::new()
                };
                let _ = writeln!(out, "    +{off:#04x} 0x{v:012X} {nm}");
            }
            for (label, off) in [
                ("自战?", 0x30usize),
                ("联防?", 0x38),
                ("首领战?", 0x40),
                ("槽28", 0x28),
                ("槽18", 0x18),
                ("槽20", 0x20),
            ] {
                let st = w::rd_u64(h, model + off).unwrap_or(0) as usize;
                let total = w::rd_i32(h, st + 0x10).unwrap_or(-1);
                let killed = w::rd_i32(h, st + 0x30).unwrap_or(-1);
                let escaped = w::rd_i32(h, st + 0x34).unwrap_or(-1);
                let esc_ids = list_size(h, w::rd_u64(h, st + 0x18).unwrap_or(0)).unwrap_or(-1);
                let esc_tok = list_size(h, w::rd_u64(h, st + 0x20).unwrap_or(0)).unwrap_or(-1);
                let _ = writeln!(
                    out,
                    "    {label} 0x{st:X}：应出 {total} / 已杀 {killed} / 已漏 {escaped}（escapedInstIds {esc_ids} / token {esc_tok}）"
                );
            }
        }
        let _ = writeln!(out, "  read_self_chain → {:?}", read_self_chain(h, center));
        let _ = writeln!(out, "  read_help_chain → {:?}", read_help_chain(h, center));
    } else {
        let _ = writeln!(out, "  （缓存里没有 DataCenter）");
    }
    match c.self_addr {
        Some(a) => {
            let _ = writeln!(out, "  地址 0x{a:X}");
            let mut line = String::new();
            for off in (0x10..=0x48usize).step_by(4) {
                let v = w::rd_i32(h, a + off).unwrap_or(-999);
                let _ = write!(line, "+{off:#04x}={v} ");
            }
            let _ = writeln!(out, "  {line}");
            let _ = writeln!(out, "  read_self → {:?}", read_self(h, a));
        }
        None => {
            let _ = writeln!(out, "  （缓存里没有 SelfBattleRoundStatus 地址）");
        }
    }

    // ---------- ⑦ 悬赏 / 机变（本回合真实排期 + 选择阶段 + 已生效） ----------
    let _ = writeln!(out, "\n== ⑦ 悬赏 / 自战排期（selfBattleInfo / effectEnemies / specialPreparation）");
    // 自己那条 `preparationStatus` 的裸字（`effectEnemies` 在实机里的位置和 dump 不一样，
    // 2026-11-25 实测 `+0x60` 读出来是空表）
    if let Some(a) = c.status_addr {
        if let Some(lp) = status_list_by_elem_class(h, a, "AutoChessBattlePreparationStatus") {
            let self_idx = c
                .scene_addr
                .and_then(|x| read_scene(h, x))
                .map(|sc| sc.self_index)
                .unwrap_or(0);
            let mut mine = 0usize;
            for it in list_items(h, lp as u64, 8) {
                let it = it as usize;
                let uid = w::rd_i32(h, it + 0x10).unwrap_or(-1);
                if self_idx > 0 && uid == self_idx {
                    mine = it;
                    break;
                }
                if mine == 0 {
                    mine = it;
                }
            }
            let _ = writeln!(
                out,
                "  自己那条 preparationStatus（selfIndex={self_idx}）0x{mine:X}："
            );
            if mine != 0 {
                for off in (0x10usize..=0x70).step_by(8) {
                    let word = w::rd_u64(h, mine + off).unwrap_or(0);
                    let mut desc = String::new();
                    if (0x1_0000..0x8000_0000_0000).contains(&word) {
                        if let Some(k) = w::rd_u64(h, word as usize) {
                            if let Some(n) = w::class_name(h, k) {
                                desc = format!("（{n}）");
                            }
                        }
                    }
                    let _ = writeln!(out, "    +0x{off:02X} = 0x{word:X}{desc}");
                }
            }
        }
    }

    // 先把这个状态对象的**原始布局**打出来（0x10~0x88）：实机偏移和 dump 不一致，
    // 靠这一段一眼能看出每个槽到底是什么类 / 什么字符串（2026-11-25 18:2x 就是这么发现的）。
    if let Some(a) = c.status_addr {
        let _ = writeln!(out, "  原始布局（0x10~0x88）：");
        for off in (0x10usize..=0x88).step_by(8) {
            let word = w::rd_u64(h, a + off).unwrap_or(0);
            if word == 0 {
                let _ = writeln!(out, "    +0x{off:02X} = 0x0");
                continue;
            }
            let mut desc = String::new();
            if (0x1_0000..0x8000_0000_0000).contains(&word) {
                if let Some(k) = w::rd_u64(h, word as usize) {
                    if let Some(n) = w::class_name(h, k) {
                        desc = format!("（{n}）");
                    }
                }
                if desc.is_empty() {
                    if let Some(t) = read_str(h, word) {
                        if !t.is_empty() && t.len() <= 64 && t.chars().all(|c| c.is_ascii_graphic()) {
                            desc = format!("「{t}」");
                        }
                    }
                }
            }
            let _ = writeln!(out, "    +0x{off:02X} = 0x{word:X}{desc}");
            // 是 List 就把「元素个数 + 第一个元素的类名 + 它的前几个字」也打出来：
            // 实机的 `SelfEnemyInfo` / `SpecialEffect` 之类布局和 dump 不一样，靠这一段定字段
            if desc.starts_with("（List") {
                let n = list_size(h, word).unwrap_or(-1);
                let first = list_items(h, word, 1).first().copied().unwrap_or(0);
                if first != 0 {
                    let ename = w::rd_u64(h, first as usize)
                        .and_then(|k| w::class_name(h, k))
                        .unwrap_or_default();
                    let mut words = String::new();
                    for q in 0..4usize {
                        let wv = w::rd_u64(h, first as usize + 0x10 + q * 8).unwrap_or(0);
                        let st = read_str(h, wv)
                            .filter(|t| !t.is_empty() && t.len() <= 48 && t.chars().all(|c| c.is_ascii_graphic()))
                            .map(|t| format!("「{t}」"))
                            .unwrap_or_default();
                        words.push_str(&format!(" +0x{:X}=0x{:X}{st}", 0x10 + q * 8, wv));
                    }
                    let _ = writeln!(out, "        ↳ {n} 条 / 元素类={ename}{words}");
                } else {
                    let _ = writeln!(out, "        ↳ {n} 条（空表）");
                }
            }
        }
    }
    let self_index = c
        .scene_addr
        .and_then(|a| read_scene(h, a))
        .map(|s| s.self_index)
        .unwrap_or(0);
    let bounty = read_bounty(h, c.status_addr, c.sd, self_index);
    match &bounty {
        Some(b) => {
            let _ = writeln!(
                out,
                "  ▶ 解析结果：来源 {} 地址 {} 应出 {} 只（{} 条）· 悬赏额外 {} 只 · 效果 {} 条",
                if b.src.is_empty() { "—" } else { &b.src },
                if b.addr.is_empty() { "—" } else { &b.addr },
                b.total,
                b.enemies.len(),
                b.extra_total,
                b.effects.len()
            );
            for e in &b.enemies {
                let _ = writeln!(
                    out,
                    "    action {:>2}  {:<28} ×{}",
                    e.action, e.enemy_id, e.count
                );
            }
            for e in &b.extra {
                let _ = writeln!(
                    out,
                    "    [悬赏] {:<28} ×{}（effectInstId {}）",
                    e.enemy_id, e.count, e.action
                );
            }
            if !b.effects.is_empty() {
                let _ = writeln!(out, "    已生效悬赏效果：{}", b.effects.join(" "));
            }
            match &b.sp {
                Some(sp) => {
                    let _ = writeln!(
                        out,
                        "    机变 spId={} 轮到第 {} 位 截止 {}  候选 {} 个：",
                        sp.sp_id.clone().unwrap_or_else(|| "—".into()),
                        sp.curr,
                        sp.fin_ts,
                        sp.options.len()
                    );
                    for o in &sp.options {
                        let _ = writeln!(
                            out,
                            "      unitId={:<28} slotId={} price={}",
                            o.unit_id, o.slot_id, o.price
                        );
                    }
                }
                None => {
                    let _ = writeln!(out, "    机变：—（不在选卡阶段）");
                }
            }
        }
        None => {
            let _ = writeln!(out, "  ▶ 解析结果：没读到（服务端 selfBattleInfo 与链上 SelfBattleData 都空）");
        }
    }
    // 原始对象：服务端那份状态（每拍下发，带 instIdList）
    if let Some(a) = c.status_addr {
        let sbi = w::rd_u64(h, a + 0x50).unwrap_or(0);
        let sbi_name = w::rd_u64(h, sbi as usize).and_then(|k| w::class_name(h, k)).unwrap_or_default();
        let n = list_size(h, w::rd_u64(h, sbi as usize + 0x10).unwrap_or(0)).unwrap_or(-1);
        let _ = writeln!(
            out,
            "  status.selfBattleInfo@0x50 = 0x{sbi:X}（{sbi_name}）enemyInfos {n} 条"
        );
        let prep = w::rd_u64(h, a + 0x40).unwrap_or(0);
        let prep_name = w::rd_u64(h, prep as usize).and_then(|k| w::class_name(h, k)).unwrap_or_default();
        let ne = list_size(h, w::rd_u64(h, prep as usize + 0x60).unwrap_or(0)).unwrap_or(-1);
        let _ = writeln!(
            out,
            "  status.preparationStatus@0x40 = 0x{prep:X}（{prep_name}）effectEnemies@0x60 {ne} 条"
        );
        let sp = w::rd_u64(h, a + 0x38).unwrap_or(0);
        let sp_name = w::rd_u64(h, sp as usize).and_then(|k| w::class_name(h, k)).unwrap_or_default();
        let effs = list_size(h, w::rd_u64(h, a + 0x68).unwrap_or(0)).unwrap_or(-1);
        let _ = writeln!(
            out,
            "  status.specialPreparation@0x38 = 0x{sp:X}（{sp_name}）· specialEffects@0x68 {effs} 条"
        );
    } else {
        let _ = writeln!(out, "  （缓存里没有 AutoChessBattleSceneStatus）");
    }
    // 原始对象：链上那几个模块（客户端副本）
    if let Some(sd) = c.sd {
        for (off, label, inner) in [
            (0x48usize, "SelfBattleData", 0x10usize),
            (0x38usize, "PrepareStateData", 0x18usize),
            (0x40usize, "SpPrepareStateData", 0x10usize),
        ] {
            match module_data(h, sd, off) {
                Some(d) => {
                    let lp = w::rd_u64(h, d + inner).unwrap_or(0);
                    let n = list_size(h, lp).unwrap_or(-1);
                    let _ = writeln!(
                        out,
                        "  链 sd+0x{off:X} {label} data=0x{d:X}（+0x{inner:X} {n} 条）"
                    );
                    // 第一条元素的裸字：`SelfEnemyInfo` 之类的布局实机与 dump 不同，靠这段定字段
                    if let Some(first) = list_items(h, lp, 1).first().copied() {
                        let fname = w::rd_u64(h, first as usize)
                            .and_then(|k| w::class_name(h, k))
                            .unwrap_or_default();
                        let mut words = String::new();
                        for q in 0..4usize {
                            let wv = w::rd_u64(h, first as usize + 0x10 + q * 8).unwrap_or(0);
                            let st = read_str(h, wv)
                                .filter(|t| {
                                    !t.is_empty()
                                        && t.len() <= 48
                                        && t.chars().all(|c| c.is_ascii_graphic())
                                })
                                .map(|t| format!("「{t}」"))
                                .unwrap_or_default();
                            words.push_str(&format!(" +0x{:X}=0x{:X}{st}", 0x10 + q * 8, wv));
                        }
                        let _ = writeln!(out, "      元素类={fname}{words}");
                        let arr = w::rd_u64(h, lp as usize + 0x10).unwrap_or(0);
                        let sz = w::rd_i32(h, lp as usize + 0x18).unwrap_or(-1);
                        let mut raw = String::new();
                        for q in 0..6usize {
                            raw.push_str(&format!(
                                " 0x{:X}",
                                w::rd_u64(h, arr as usize + 0x20 + q * 8).unwrap_or(0)
                            ));
                        }
                        let _ = writeln!(
                            out,
                            "      list 头：items=0x{arr:X} size={sz}；数组前 6 个 qword:{raw}"
                        );
                    }
                }
                None => {
                    let _ = writeln!(out, "  链 sd+0x{off:X} {label} ——（模块没建）");
                }
            }
        }
    }
    // DataCenter 上也有一份：`<globalBattleEffects>k__BackingField@0x48`（2.8.01 的构建资料）。
    // 注意 `+0x40` 是 `<lastBattleResult>`（`Dictionary<int,int>`）—— 按 List 读会拿到垃圾条数。
    if let Some(center) = c.center_addr {
        let lp = w::rd_u64(h, center + 0x48).unwrap_or(0);
        let n = list_size(h, lp).unwrap_or(-1);
        let first_cls = list_items(h, lp, 1)
            .first()
            .and_then(|v| w::rd_u64(h, *v as usize))
            .and_then(|k| w::class_name(h, k))
            .unwrap_or_default();
        let _ = writeln!(out, "  DataCenter.globalBattleEffects@0x48：{n} 条（元素类 {first_cls}）");
    }

    // ---------- ⑧ 本局战场（`DataCenter.battleData` → `LevelData.levelId`） ----------
    let _ = writeln!(out, "\n== ⑧ 本局战场（`DataCenter.battleData` → `LevelData.levelId`）");
    if let Some(center) = c.center_addr {
        for off in [0xE8usize, 0xD8] {
            let model = w::rd_u64(h, center + off).unwrap_or(0);
            let name = w::rd_u64(h, model as usize)
                .and_then(|k| w::class_name(h, k))
                .unwrap_or_default();
            let _ = writeln!(out, "  DataCenter+0x{off:X} = 0x{model:X}（{name}）");
            if !name.contains("AutoChessBattleDataModel") {
                continue;
            }
            // 交叉核对：DataCenter 自己身上还有个 `act3autochess_mNN` 字符串（实机在 0xA0 附近，
            // 但 dump 写的是 `m_lockChecker` —— 布局又不一样，所以这里**扫一段**而不是写死偏移）
            let mut stageish: Vec<String> = Vec::new();
            for off2 in (0x78usize..=0xB8).step_by(8) {
                let sp = w::rd_u64(h, center + off2).unwrap_or(0);
                if sp == 0 {
                    continue;
                }
                if let Some(t) = read_str(h, sp) {
                    if t.contains("act3autochess_m") && battlefield_of_ids(&t, "").is_some() {
                        stageish.push(format!("+0x{off2:X}={t}"));
                    }
                }
            }
            let _ = writeln!(
                out,
                "    交叉核对（DataCenter 身上的关卡 id 字符串）：{}",
                if stageish.is_empty() { "（没找到）".to_string() } else { stageish.join(" ") }
            );
            for loff in [0x60usize, 0x48, 0x90] {
                let level = w::rd_u64(h, model as usize + loff).unwrap_or(0);
                let lname = w::rd_u64(h, level as usize)
                    .and_then(|k| w::class_name(h, k))
                    .unwrap_or_default();
                if level == 0 || !lname.contains("LevelData") {
                    let _ = writeln!(out, "    +0x{loff:X} = 0x{level:X}（{lname}）");
                    continue;
                }
                let lid =
                    read_str(h, w::rd_u64(h, level as usize + 0x18).unwrap_or(0)).unwrap_or_default();
                let mid =
                    read_str(h, w::rd_u64(h, level as usize + 0x20).unwrap_or(0)).unwrap_or_default();
                let seed = w::rd_i32(h, level as usize + 0xA8).unwrap_or(-1);
                let _ = writeln!(
                    out,
                    "    +0x{loff:X} LevelData 0x{level:X} levelId={lid:?} mapId={mid:?} randomSeed={seed}"
                );
                let _ = writeln!(
                    out,
                    "       → 解析：{}",
                    match battlefield_of_ids(&lid, &mid) {
                        Some(b) => format!("战场 {b}"),
                        None => "认不出（`levelId` 形状不对；HUD 会退回「本局页识别」）".to_string(),
                    }
                );
            }
        }
    } else {
        let _ = writeln!(out, "  （缓存里没有 AutoChessDataCenter，这一节读不到）");
    }
    out
}

// ---------------------------------------------------------------------------
// 整局排期宿主（ADR-0208）：`AutoChessBattleSceneLoadingReadyUp.roundEnemies@0x18`
//
// 客户端在 LoadingReadyUp 时把 15 回合排期转成这份 `List<AutoChessBattleRoundEnemyInfo>` 发出，
// 协议对象被 `ProtocolRegistry` 缓存（ADR-0151 §2）。`AutoChessGameManager` 的
// `levelEnemyManager.m_roundEnemyData` 是逐回合填充的工作字典，不是整局表（ADR-0207 的候选）；
// 旧扫堆 + 累计拼接已由 ADR-0209 删除。
// ---------------------------------------------------------------------------

/// 现构建 `AutoChessGameManager.dataCenter`（其他诊断用；旧 dump：0x38）。
#[cfg(target_os = "windows")]
const GM_DATA_CENTER_OFF: usize = 0x40;
/// `AutoChessBattleSceneLoadingReadyUp` 的类指针（现构建进程内缓存；换 pid 重认）。
#[cfg(target_os = "windows")]
static LRU_CLASS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// 上面那个类指针属于哪个游戏 pid。
#[cfg(target_os = "windows")]
static LRU_CLASS_PID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// LoadingReadyUp 整局表的尝试次数 / 上次尝试时刻（节流用；不设次数上限，冻结后自然不再试）。
#[cfg(target_os = "windows")]
static LRU_TRY_STATE: std::sync::Mutex<(u32, u64)> = std::sync::Mutex::new((0, 0));

/// 读一张 `List<AutoChessBattleRoundEnemyInfo>`（`AutoChessBattleSceneLoadingReadyUp.roundEnemies@0x18`）。
/// 返回 `(对象地址, 回合, 行, 异常说明)`；行字段与 `RoundEnemy` 同形（type@0x10 / key@0x18 /
/// action@0x20 / count@0x24 / round@0x28）。
#[cfg(target_os = "windows")]
fn read_round_info_list(
    h: w::Handle,
    list: u64,
) -> (Vec<(usize, u32, LiveRound)>, Vec<String>) {
    let mut rows = Vec::new();
    let mut notes = Vec::new();
    for it in list_items(h, list, 1024) {
        let it = it as usize;
        let kind = w::rd_i32(h, it + 0x10).unwrap_or(-1);
        let key = read_str(h, w::rd_u64(h, it + 0x18).unwrap_or(0)).unwrap_or_default();
        let action = w::rd_i32(h, it + 0x20).unwrap_or(0);
        let count = w::rd_i32(h, it + 0x24).unwrap_or(-1);
        let round = w::rd_i32(h, it + 0x28).unwrap_or(-1);
        if !(1..=15).contains(&round) {
            notes.push(format!("行 round={round} 越界（{key:?}）"));
            continue;
        }
        if !is_enemy_key(&key) {
            notes.push(format!("R{round} 非敌人键 {key:?}"));
            continue;
        }
        if !(0..=50).contains(&count) {
            notes.push(format!("R{round} {key} 只数越界 {count}"));
            continue;
        }
        rows.push((
            it,
            round as u32,
            LiveRound {
                key,
                count,
                action,
                kind,
            },
        ));
    }
    (rows, notes)
}

/// 一次拿全本局排期（ADR-0208）：`AutoChessBattleSceneLoadingReadyUp.roundEnemies@0x18`
/// 是客户端 LoadingReadyUp 时把 `m_roundEnemyData` 全 15 回合转成的请求列表，协议对象一直留在
/// `ProtocolRegistry` 里。用「当前回合的服务端权威行」校验它属于本局（旧局的表对不上当前回合），
/// 拿到就整份返回。间隔 10 s 节流（要扫堆找类/实例，不能每拍做）、不设次数上限（冻结后自然停）；
/// 每次尝试的输入、候选与被拒原因写 `[lru]`。
#[cfg(target_os = "windows")]
fn try_lru_schedule(
    app: &tauri::AppHandle,
    h: w::Handle,
    auth: &[LiveRound],
    cur_round: i32,
) -> Option<BTreeMap<u32, Vec<LiveRound>>> {
    let now = now_ms();
    let attempt = {
        let mut g = LRU_TRY_STATE
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if now.saturating_sub(g.1) < 10_000 {
            return None;
        }
        g.0 += 1;
        g.1 = now;
        g.0
    };
    let sig = |rows: &[LiveRound]| -> std::collections::BTreeSet<(i32, String, i32)> {
        display_round_of(rows)
            .into_iter()
            .map(|r| (r.action, r.key, r.kind))
            .collect()
    };
    let sig_text = |s: &std::collections::BTreeSet<(i32, String, i32)>| -> String {
        s.iter()
            .map(|(a, k, t)| format!("{a}:{k}:t{t}"))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let want_sig = sig(auth);
    let t0 = Instant::now();
    crate::log_line(
        app,
        &format!(
            "[lru] 尝试#{attempt} R{cur_round} auth={} 行 [{}]",
            auth.len(),
            sig_text(&want_sig)
        ),
    );
    let round = cur_round as u32;
    let Some(pid) = w::find_pid(GAME_EXE) else {
        crate::log_line(app, "[lru]   失败：没找到 Arknights.exe");
        return None;
    };
    let mut cls = LRU_CLASS.load(Ordering::SeqCst);
    let mut class_text = "缓存".to_string();
    if cls == 0 || LRU_CLASS_PID.load(Ordering::SeqCst) != pid {
        let regions = w::regions(h);
        let module = w::regions_module(h);
        let name = "AutoChessBattleSceneLoadingReadyUp";
        let mut classes = class_from_names_split(h, &module, &regions, &[name]);
        if classes.is_empty() {
            classes = class_from_names_split(h, &regions, &regions, &[name]);
        }
        cls = classes.first().map(|(c, _)| *c).unwrap_or(0);
        if cls == 0 {
            crate::log_line(
                app,
                &format!(
                    "[lru]   失败：类名解析不到 LoadingReadyUp（{} ms）",
                    t0.elapsed().as_millis()
                ),
            );
            return None;
        }
        class_text = "新认".to_string();
        LRU_CLASS.store(cls, Ordering::SeqCst);
        LRU_CLASS_PID.store(pid, Ordering::SeqCst);
    }
    let regions = w::regions(h);
    let mut slots = 0usize;
    let mut valid_class = 0usize;
    let mut fifteen = 0usize;
    let mut rejects: Vec<String> = Vec::new();
    let mut best: Option<(BTreeMap<u32, Vec<LiveRound>>, usize, usize)> = None;
    for slot in instances_of_class(h, &regions, cls, usize::MAX) {
        slots += 1;
        let head = w::rd_u64(h, slot).unwrap_or(0);
        if w::class_name(h, head).as_deref() != Some("AutoChessBattleSceneLoadingReadyUp") {
            continue;
        }
        valid_class += 1;
        let list = w::rd_u64(h, slot + 0x18).unwrap_or(0);
        let (rows, notes) = read_round_info_list(h, list);
        if rows.is_empty() {
            continue;
        }
        let mut map: BTreeMap<u32, Vec<LiveRound>> = BTreeMap::new();
        let mut n = 0usize;
        for (_, r, row) in rows {
            n += 1;
            map.entry(r).or_default().push(row);
        }
        if map.len() < 15 {
            if rejects.len() < 4 {
                rejects.push(format!("@0x{slot:X} 只有 {} 回合（{} 行）", map.len(), n));
            }
            continue;
        }
        fifteen += 1;
        let cur_raw = map.get(&round).cloned().unwrap_or_default();
        let got_sig = sig(&cur_raw);
        if got_sig.is_empty()
            || !(want_sig.is_subset(&got_sig) || got_sig.is_subset(&want_sig))
        {
            if rejects.len() < 4 {
                rejects.push(format!(
                    "@0x{slot:X} R{round} 校验不符：LRU[{}] auth[{}]{}",
                    sig_text(&got_sig),
                    sig_text(&want_sig),
                    if notes.is_empty() {
                        String::new()
                    } else {
                        format!("（{} 条读行异常）", notes.len())
                    }
                ));
            }
            continue;
        }
        let norm: BTreeMap<u32, Vec<LiveRound>> = map
            .iter()
            .map(|(r, rows)| (*r, display_round_of(rows)))
            .collect();
        if best.as_ref().map(|(_, t, _)| n > *t).unwrap_or(true) {
            best = Some((norm, n, slot));
        }
    }
    match &best {
        Some((m, n, slot)) => crate::log_line(
            app,
            &format!(
                "[lru]   成功 @0x{slot:X}：{n} 行 / {} 回合（类{} 0x{cls:X}；槽 {slots}，类校验过 {valid_class}，15 回合 {fifteen}；{} ms）",
                m.len(),
                class_text,
                t0.elapsed().as_millis()
            ),
        ),
        None => {
            crate::log_line(
                app,
                &format!(
                    "[lru]   失败：类{} 0x{cls:X}；槽 {slots}，类校验过 {valid_class}，15 回合 {fifteen}（{} ms）",
                    class_text,
                    t0.elapsed().as_millis()
                ),
            );
            for r in rejects.iter() {
                crate::log_line(app, &format!("[lru]   {r}"));
            }
        }
    }
    best.map(|(m, _, _)| m)
}

/// 一回合的展示口径：主类型（SPECIAL 不投票）+ 只留同类型行 —— 和 HUD 累计 / 上屏那份一致。
#[cfg(target_os = "windows")]
pub(crate) fn display_round_of(rows: &[LiveRound]) -> Vec<LiveRound> {
    let kind = dominant_round_kind(rows);
    union_round_rows(&[], rows, kind)
}

/// `enemyType` 下标 → 人话（取自 `autochess_enemies.json` 的 `typeIdentifier`，1 起）。
/// 只给临时诊断看，不进业务逻辑。
#[cfg(target_os = "windows")]
fn type_name_live(k: i32) -> &'static str {
    const N: [&str; 10] = [
        "?",
        "SPECIAL特异",
        "FLY飞行",
        "TIMES频次",
        "ELEMENT元素",
        "DOT持续",
        "INVISIBLE隐匿",
        "REFLECTION折射",
        "CRITIC致命",
        "REBORN复苏",
    ];
    N.get(k as usize).copied().unwrap_or("?")
}

/// **自战计数**（ADR-0048 的「定位」补上，2026-11-25）：
///
/// `AutoChessDataCenter.battleStatus@0xF0` → `AutoChessBattleStatusDataModel`
///   → `.m_selfBattleStatusInfo@0x20`（`Dictionary<int, SelfBattleRoundStatus>`，ADR-0123）
///   → `SelfBattleRoundStatus` 的 `enemyCntInTotal@0x10` / `enemyKilledCnt@0x30` / `enemyEscapedCnt@0x34`
///
/// 以前是靠形状扫 + 类名收口，扫不中（`SelfBattleRoundStatus` 是**嵌套类**，类名是
/// `AutoChessBattleStatusDataModel.SelfBattleRoundStatus`，而且它是模型里的一个字段、不是独立对象池）。
/// 现在从 DataCenter 一路点读，用类名做校验，读不到就返回 None（退回原来那条扫堆路）。
#[cfg(target_os = "windows")]
/// `AutoChessDataCenter` 里 `battleStatus` 的真实偏移：**`+0xF0`**。
/// 旧版资料写 `+0xE0`，实机（2026-11-25）与
/// 2.8.01 的构建资料都是 `+0xF0`。两个都试只是兼顾客端换版，用类名收口。
#[cfg(target_os = "windows")]
fn battle_status_model(h: w::Handle, center: usize) -> Option<usize> {
    for off in [0xF0usize, 0xE0] {
        let model = w::rd_u64(h, center + off).unwrap_or(0) as usize;
        if model == 0 {
            continue;
        }
        let Some(name) = w::rd_u64(h, model).and_then(|k| w::class_name(h, k)) else {
            continue;
        };
        if name.contains("AutoChessBattleStatusDataModel") {
            return Some(model);
        }
    }
    None
}

/// **首领回合的干员输出**（`AutoChessBattleStatusDataModel.bossDamageList`，ADR-0116）。
///
/// 2026-11-24 客户端新加的模型（09-24 的 `旧版取证资料` 里没有）：领袖战右侧那块「伤害排行」
/// 就是它排序后画的 —— 对领袖伤害最高的三名干员、各自占**领袖总生命**的百分比。所以这里读到
/// 的就是**游戏自己认的那个数**，不需要我们另算伤害。
///
/// 列表在 `battleStatus@0x48`（`<bossDamageList>k__BackingField`），每项
/// `AutoChessBossDamageDataItemModel { uidIndex@0x10, chessId@0x14, damage@0x18 }`（三个都是 `int`）。
///
/// 同时把领袖的**当前**生命带回来：`BossBattleData.bossHp@0x10`（`DataCenter+0x88`）只减不增，
/// 调用方取「本回合见到的最大值」当百分比的分母。
/// **本局本回合的领袖总生命估计** = 见到的 `bossHp` 最大值。
///
/// `BossBattleData.bossHp` 是**当前剩余**，只减不增；面板的百分比分母是总生命。开战那一拍
/// 读到的基本就是满血，之后取最大即可。键带 `AutoChessDataCenter` 地址：换局就重算，
/// 上一局 R14 的满血不会被当成本局的。
#[cfg(target_os = "windows")]
fn boss_hp_ceiling(center: usize, round: i32, hp: i32) -> i32 {
    static CEIL: Mutex<Option<(usize, i32, i32)>> = Mutex::new(None);
    let mut g = CEIL.lock().unwrap_or_else(|e| e.into_inner());
    match *g {
        Some((c, r, v)) if c == center && r == round => {
            let m = v.max(hp);
            *g = Some((c, r, m));
            m
        }
        _ => {
            *g = Some((center, round, hp));
            hp
        }
    }
}

/// **首领回合的干员输出**（ADR-0116）写一行 [`bossdmg`] 日志。
///
/// 用户给的口径是「游戏里显示对领袖伤害最高的三名干员的伤害占比」——所以这一行**按伤害排序**
/// 写前几名（伤害 + 占领袖总生命的百分比），实机对着领袖战右侧那块面板就能核。
/// 节流 5 s（同回合、同阶段），一局两个首领回合最多几十行。
#[cfg(target_os = "windows")]
fn log_boss_damage(app: &tauri::AppHandle, st: &LiveStatus, scene: Option<&LiveScene>) {
    static LAST: Mutex<Option<(i32, i32, Instant)>> = Mutex::new(None);
    let now = Instant::now();
    {
        let mut g = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((r, s, at)) = *g {
            if r == st.round && s == st.state && now.duration_since(at) < Duration::from_secs(5) {
                return;
            }
        }
        *g = Some((st.round, st.state, now));
    }
    let mut rows = st.boss_damage.clone();
    rows.sort_by(|a, b| b.damage.cmp(&a.damage).then_with(|| a.uid.cmp(&b.uid)));
    let top: Vec<String> = rows
        .iter()
        .take(5)
        .map(|r| {
            let pct = if st.boss_hp > 0 {
                format!(" ({:.1}%)", r.damage as f64 * 100.0 / st.boss_hp as f64)
            } else {
                String::new()
            };
            format!("P{} chess={} dmg={}{}", r.uid, r.chess, r.damage, pct)
        })
        .collect();
    let per_player: Vec<String> = st
        .boss_players
        .iter()
        .map(|p| format!("P{} {:.1}%", p.uid, p.ratio * 100.0))
        .collect();
    // 服务端自己算的「每人领袖伤害」（ADR-0204 §16）：与上行那行并排看，差就是客户端没上报的部分
    let per_damage: Vec<String> = st
        .players
        .iter()
        .map(|p| format!("P{}={}", p.uid, p.boss_damage))
        .collect();
    crate::log_line(
        app,
        &format!(
            "[bossdmg] R{} state={} mode={} boss={} hp={} 血条左={} n={} total={} | {} | 每人 {} | 服务端 {}",
            st.round,
            st.state,
            scene.and_then(|s| s.mode_id.as_deref()).unwrap_or("-"),
            scene.and_then(|s| s.boss_id.as_deref()).unwrap_or("-"),
            st.boss_hp,
            if st.boss_hp_ratio >= 0.0 {
                format!("{:.1}%", st.boss_hp_ratio * 100.0)
            } else {
                "—".to_string()
            },
            st.boss_damage.len(),
            st.boss_total,
            top.join(" · "),
            if per_player.is_empty() { "—".to_string() } else { per_player.join(" · ") },
            if per_damage.is_empty() { "—".to_string() } else { per_damage.join(" · ") }
        ),
    );
}

/// **领袖血条的剩余比例**（`AutoChessBattleStatusDataModel.bossBattleStatus@0x40` →
/// `BossBattleRoundStatus.bossHpRatio@0x1c`，0~1；`-1` = 没读到）。
///
/// 面板上每行的百分比就是拿同一份「总生命」做分母，所以这一格和面板是**同一本账**；
/// 但它只记「打掉了多少」，不记是谁打的 —— 见 ADR-0204 §4。
#[cfg(target_os = "windows")]
fn boss_hp_ratio_of(h: w::Handle, center: usize) -> f32 {
    let Some(model) = battle_status_model(h, center) else {
        return -1.0;
    };
    let st = w::rd_u64(h, model + 0x40).unwrap_or(0) as usize;
    if st == 0 {
        return -1.0;
    }
    let r = rd_f32(h, st + 0x1c).unwrap_or(f32::NAN);
    if r.is_finite() && (0.0..=1.01).contains(&r) {
        r
    } else {
        -1.0
    }
}

#[cfg(target_os = "windows")]
fn read_boss_damage(h: w::Handle, center: usize) -> Option<(Vec<LiveBossDamageRow>, i32)> {
    let model = battle_status_model(h, center)?;
    let lp = w::rd_u64(h, model + 0x48).unwrap_or(0);
    let mut rows: Vec<LiveBossDamageRow> = Vec::new();
    for it in list_items(h, lp, 64) {
        let it = it as usize;
        let uid = w::rd_i32(h, it + 0x10).unwrap_or(0);
        let chess = w::rd_i32(h, it + 0x14).unwrap_or(0);
        let damage = w::rd_i32(h, it + 0x18).unwrap_or(0) as i64;
        // 形状自检：玩家序号 1~8、棋子 id 非负、伤害非负 —— 读错对象时这一行直接丢掉
        if !(1..=8).contains(&uid) || !(0..=100_000).contains(&chess) || damage < 0 {
            continue;
        }
        rows.push(LiveBossDamageRow { uid, chess, damage });
    }
    let body = w::rd_u64(h, center + 0x88).unwrap_or(0) as usize;
    let boss_hp = if body != 0 {
        w::rd_i32(h, body + 0x10).unwrap_or(0)
    } else {
        0
    };
    Some((rows, boss_hp))
}

/// **每位玩家对领袖造成的伤害**（客户端 `AutoChessPlayerDataModel`，ADR-0116 §4）。
///
/// 链：`AutoChessDataCenter +0xF8 → AutoChessPlayerDataModel +0x18 →
/// ListDict<int, ScenePlayerData>`，每项 `index@0x10 · hp@0x50 · bossDamageRatio@0x54(float)`。
///
/// 为什么不用服务端那份：`AutoChessBattlePlayerRuntimeInfo` 只有 hp / 商店 / 在线，没有这一格。
/// 客户端这份是给玩家头像上的「领袖伤害 20% / 50% / 80%」徽章用的，战斗中一直在刷。
#[cfg(target_os = "windows")]
fn read_boss_players(h: w::Handle, center: usize, boss_hp: i32) -> Vec<LiveBossPlayerDamage> {
    let model = w::rd_u64(h, center + 0xF8).unwrap_or(0) as usize;
    if model == 0 {
        return Vec::new();
    }
    let Some(name) = w::rd_u64(h, model).and_then(|k| w::class_name(h, k)) else {
        return Vec::new();
    };
    if !name.contains("AutoChessPlayerDataModel") {
        return Vec::new();
    }
    let lp = w::rd_u64(h, model + 0x18).unwrap_or(0);
    let mut out = Vec::new();
    for (uid, va) in list_dict_pairs(h, lp, 8) {
        if !(1..=4).contains(&uid) {
            continue;
        }
        let va = va as usize;
        // 形状自检：生命 0~99、比例 0~100（游戏可能存 0~1 也可能存百分数，两种都收）
        let index = w::rd_i32(h, va + 0x10).unwrap_or(uid);
        let hp = w::rd_i32(h, va + 0x50).unwrap_or(0);
        let Some(raw) = rd_f32(h, va + 0x54) else { continue };
        if !(1..=4).contains(&index) || !(0..=99).contains(&hp) || !(0.0..=100.0).contains(&raw) {
            continue;
        }
        // > 1.5 按百分数收（0~1 的比例最大也就 1）
        let ratio = if raw > 1.5 { f64::from(raw) / 100.0 } else { f64::from(raw) };
        let damage = if boss_hp > 0 {
            (ratio * f64::from(boss_hp)).round() as i64
        } else {
            0
        };
        out.push(LiveBossPlayerDamage { uid, ratio, damage });
    }
    out.sort_by_key(|p| p.uid);
    out
}

/// **`ListDict<string, T>`**：与 int 键同一套头，每条 16 字节（`String* key@0`、`value@8`）。
#[cfg(target_os = "windows")]
fn list_dict_str_pairs(h: w::Handle, lp: u64, max: usize) -> Vec<(String, u64)> {
    crate::memread::list_dict_str_pairs(&LiveMem(h), lp, max)
}

/// **每名干员的总输出**（`BattleLogger.BattleStats.charAdvancedStats`，实验性，ADR-0116 §6）。
///
/// 链：`AutoChessDataCenter +0xF0 → battleStatus +0x20` 的 `SelfBattleRoundStatus +0x38`
/// → `Scheduler +0x130` = `BattleController` → `+0xD8` = `BattleLogger` → `+0x30` = `BattleStats`
/// → `charAdvancedStats@0x30`（`ListDict<string charId, CharAdvancedStats>`）→ `outputDamageTotal@0x20`。
///
/// 这是**打所有敌人**的总输出（不分首领），只作「游戏只留榜单前三」之外的一条参考线；
/// 每一步都按类名 / 值域自检，读不到就返回空，宁可不画。
#[cfg(target_os = "windows")]
fn battle_logger(h: w::Handle, center: usize) -> Option<usize> {
    let (st, _) = self_battle_status(h, center)?;
    battle_logger_of(h, st)
}

/// `BattleController`（本场战斗的那个实例）：`SelfBattleRoundStatus +0x38 → Scheduler +0x130`。
#[cfg(target_os = "windows")]
fn battle_controller(h: w::Handle, center: usize) -> Option<usize> {
    let (st, _) = self_battle_status(h, center)?;
    let s = w::rd_u64(h, st + 0x38).unwrap_or(0) as usize;
    if s == 0 {
        return None;
    }
    let bc = w::rd_u64(h, s + 0x130).unwrap_or(0) as usize;
    if bc == 0 || w::class_name(h, class_of(h, bc)).as_deref() != Some("BattleController") {
        return None;
    }
    Some(bc)
}

/// **这一场战斗已经打了多久**（游戏自己的钟，`BattleController.m_realPlayTime@0x28C`，秒，f32）。
///
/// 返回 `(BattleController 地址, 秒数)`：地址是这一场战斗的身份 —— 换场时地址会变，
/// 用它把「上一场还没销毁的时钟」和「新一场的时钟」分开（2026-12-11 实机：R15 开打那几拍
/// 读到的 204 s 其实是 R14 的钟，新一场从 0 起算，结算时 148 s）。
#[cfg(target_os = "windows")]
fn battle_clock_of(h: w::Handle, center: usize) -> Option<(usize, f32)> {
    let bc = battle_controller(h, center)?;
    let t = w::rd_f32(h, bc + 0x28c)?;
    if !t.is_finite() || t < 0.0 {
        return None;
    }
    Some((bc, t))
}

/// **这一场战斗的游戏内时钟**（`BattleController` 静态字段 `s_fixedPlayTime`，32.32 定点）。
///
/// 与 [`battle_clock_of`] 的 `m_realPlayTime` 不同：后者累加 `Time.unscaledDeltaTime`，
/// 是真实秒数、不跟倍速走；这里的 `s_fixedPlayTime` 每帧按固定步长累加，2 倍速下走得快一倍。
/// 两者相除就是实际倍速（2026-12-11 实测口径：`FP` 低 32 位是小数，除数 `2^32`）。
///
/// 静态字段块：`Il2CppClass* @0`（对象头）→ `static_fields @0xB8` → `+0x18`。
#[cfg(target_os = "windows")]
fn battle_game_secs(h: w::Handle, bc: usize) -> Option<f32> {
    let klass = w::rd_u64(h, bc).unwrap_or(0) as usize;
    if klass == 0 {
        return None;
    }
    let statics = w::rd_u64(h, klass + 0xB8).unwrap_or(0) as usize;
    if statics == 0 {
        return None;
    }
    fp_secs(w::rd_i64(h, statics + 0x18)?)
}

/// `FP`（32.32 定点）→ 秒。低 32 位是小数，除数是 `2^32`。
#[cfg(target_os = "windows")]
fn fp_secs(raw: i64) -> Option<f32> {
    let secs = raw as f64 / 4_294_967_296.0;
    if !secs.is_finite() || !(0.0..=86_400.0).contains(&secs) {
        return None;
    }
    Some(secs as f32)
}

/// 当前倍速档（`BattleController.m_speedLevel@0x230`）：1 = 标准、2 = 快速。
#[cfg(target_os = "windows")]
fn battle_speed_level(h: w::Handle, bc: usize) -> i32 {
    w::rd_i32(h, bc + 0x230).unwrap_or(-1)
}

/// 从**指定的一条** `SelfBattleRoundStatus` 拿 `BattleLogger`。
///
/// 与 [`battle_logger`] 同一条链，只是不自己挑条目 —— 多条目诊断（`[selfdict]`）要能逐条读。
#[cfg(target_os = "windows")]
fn battle_logger_of(h: w::Handle, st: usize) -> Option<usize> {
    let s = w::rd_u64(h, st + 0x38).unwrap_or(0) as usize;
    if s == 0 {
        return None;
    }
    let bc = w::rd_u64(h, s + 0x130).unwrap_or(0) as usize;
    if bc == 0 || w::class_name(h, class_of(h, bc)).as_deref() != Some("BattleController") {
        return None;
    }
    // `m_logger` 在 11-24 构建挪到了 **0xE0**（09-24 的 dump 是 0xD8，那格现在是
    // `m_tempLifePointDict`）。两格都试、按类名收口。
    for off in [0xE0usize, 0xD8] {
        let lg = w::rd_u64(h, bc + off).unwrap_or(0) as usize;
        if lg != 0 && w::class_name(h, class_of(h, lg)).as_deref() == Some("BattleLogger") {
            return Some(lg);
        }
    }
    None
}

/// **`Dictionary<int, T>` 的条目**：`_entries@0x18`（`Entry[]`），每条 **0x18** 字节
/// （`hashCode@0`、`next@4`、`key@8`、`value@0x10`），数组数据在 `+0x20`。
///
/// 和 [`list_dict_pairs`]（`ListDict<int, T>`，16 字节一条、键在 `@0`、值在 `@8`）**不是同一套布局**：
/// `m_selfBattleStatusInfo` 的 dump 类型是 `Dictionary<int, SelfBattleRoundStatus>`，所以这里先按
/// 字典布局读；读出来的值一个都认不出 `SelfBattleRoundStatus` 时，[`self_battle_status`] 会再用
/// `ListDict` 那套布局兜一遍（两套都试过才判「没有」）。
#[cfg(target_os = "windows")]
fn dict_int_entries(h: w::Handle, dict: usize, max: usize) -> Vec<(i32, usize)> {
    crate::memread::dict_int_entries(&LiveMem(h), dict, max)
}

/// **自己那条 `SelfBattleRoundStatus`**（`m_selfBattleStatusInfo@0x20`，ADR-0123）。
///
/// 字典是 `Dictionary<int playerIndex, SelfBattleRoundStatus>` —— **4 人各一条**，键就是全局玩家
/// 序号（1~4，与 `SceneGameData.selfIndex` / `bossDamageList.uid` 同一套）。
///
/// 以前这里挑「第一条类名对得上的」：视角切到队友时桶序会变，于是有时读到**队友**那条
/// （他的干员输出进表），有时读到没人模拟的那条（整块空）。改成按 `selfPlayerIndex@0x38` 取自己。
#[cfg(target_os = "windows")]
fn self_battle_status(h: w::Handle, center: usize) -> Option<(usize, i32)> {
    let model = battle_status_model(h, center)?;
    let dict = w::rd_u64(h, model + 0x20).unwrap_or(0) as usize;
    if dict == 0 {
        return None;
    }
    // 字典布局读出来不一定是对的：两套布局依次读，每个值按类名过滤；都试过才判「没有」
    let pairs: Vec<(i32, usize)> =
        crate::memread::dict_int_entries_validated(&LiveMem(h), dict, 8, |v| {
            w::class_name(h, class_of(h, v)).as_deref() == Some("SelfBattleRoundStatus")
        });
    if pairs.is_empty() {
        return None;
    }
    let me = w::rd_i32(h, center + 0x38).unwrap_or(0);
    // ① 1 基（本仓其它玩家序号都是 1~4）；② 0 基字典的兜底；③ 序号读不到时退回第一条
    let pick = pairs
        .iter()
        .find(|(k, _)| me > 0 && *k == me)
        .or_else(|| pairs.iter().find(|(k, _)| me > 0 && *k == me - 1))
        .or_else(|| pairs.first());
    pick.map(|(k, v)| (*v, *k))
}

/// **正在看谁**（`AutoChessObModel.m_playerViewIndex@0x1C`；0 = 没读到 / 不在看板模式）。
///
/// `view` 切到队友时客户端只模拟被看那一场，于是我们读到的那条 `BattleStats` 里就是**他的**
/// 干员 —— 输出表必须据此停读（ADR-0123 §3.7）。
#[cfg(target_os = "windows")]
fn view_player_index(h: w::Handle, center: usize) -> i32 {
    let ob = w::rd_u64(h, center + 0x118).unwrap_or(0) as usize;
    if ob == 0 {
        return 0;
    }
    w::rd_i32(h, ob + 0x1C).unwrap_or(0)
}

/// **这一拍算不算「正在看队友」**（ADR-0128）。
///
/// `view` 偶尔读到 0（`obModel` 刚换、还没进看板模式、对象重建的一拍）。旧写法把它当「回到
/// 自己」，于是观战期间**偶尔放行的一拍**会把被观战那场的统计读成我们的 —— 用户 2026-12-08
/// 看到的就是「一切视角，输出卡里就多出几个标着联防的棋子」。
///
/// 所以 `view == 0` 不算「回到自己」，而是沿用 30 s 内最近一次非零读数。
#[cfg(target_os = "windows")]
fn spectating_now(self_idx: i32, view_idx: i32) -> bool {
    static LAST: Mutex<Option<(i32, u64)>> = Mutex::new(None);
    let now = now_ms();
    let mut g = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if view_idx > 0 {
        *g = Some((view_idx, now));
        return self_idx > 0 && view_idx != self_idx;
    }
    match *g {
        Some((v, ts)) if now.saturating_sub(ts) < 30_000 => self_idx > 0 && v != self_idx,
        _ => false,
    }
}

/// **每条 `SelfBattleRoundStatus` 各自读到什么**：`键(n=条数: 前两名 charId)`。
///
/// 只给「正在看队友」时用一行（ADR-0127）。要回答的是：视角切过去以后，我们那条是
/// ①被客户端改成观战对象的统计，②还是仍在、只是没人更新，③还是字典键被重新编号了。
/// 光看「选中的那条」永远分不清这三者。
#[cfg(target_os = "windows")]
fn char_source_entries(h: w::Handle, center: usize) -> String {
    let Some(model) = battle_status_model(h, center) else { return "model=0".into() };
    let dict = w::rd_u64(h, model + 0x20).unwrap_or(0) as usize;
    let pairs: Vec<(i32, usize)> = dict_int_entries(h, dict, 8)
        .into_iter()
        .filter(|(_, v)| w::class_name(h, class_of(h, *v)).as_deref() == Some("SelfBattleRoundStatus"))
        .collect();
    if pairs.is_empty() {
        return "entries=0".into();
    }
    let mut parts: Vec<String> = Vec::new();
    for (k, st) in pairs {
        let rows = match battle_logger_of(h, st) {
            Some(lg) => char_output_of_logger(h, lg),
            None => Vec::new(),
        };
        let head: Vec<String> = rows
            .iter()
            .take(2)
            .map(|r| format!("{}={:.0}", r.char_id, r.damage))
            .collect();
        parts.push(format!("{k}(n={}: {})", rows.len(), head.join(",")));
    }
    parts.join(" ")
}

/// 视角切换时把 [`char_source_entries`] 写一行；同一回合同一视角只写一次。
#[cfg(target_os = "windows")]
fn log_status_entries(app: &tauri::AppHandle, round: i32, view: i32, body: &str) {
    static LAST: Mutex<Option<(i32, i32)>> = Mutex::new(None);
    let mut g = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if *g == Some((round, view)) {
        return;
    }
    *g = Some((round, view));
    drop(g);
    crate::log_line(app, &format!("[selfdict-all] R{round} view=P{view} {body}"));
}

/// 视角状态变化时写一行 `[charsrc]`（换视角 / 切回来各一次，不刷屏）。
#[cfg(target_os = "windows")]
fn log_spectate(app: &tauri::AppHandle, round: i32, spectating: bool, self_idx: i32, view_idx: i32) {
    static LAST: Mutex<Option<(i32, bool)>> = Mutex::new(None);
    let mut g = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let now = (round, spectating);
    if *g == Some(now) {
        return;
    }
    *g = Some(now);
    drop(g);
    if spectating {
        crate::log_line(
            app,
            &format!(
                "[charsrc] R{round} 正在看 P{view_idx}（自己 P{self_idx}）→ 输出表停读，保持自己的数"
            ),
        );
    } else {
        crate::log_line(app, &format!("[charsrc] R{round} 回到自己的视角（P{self_idx}）→ 输出表恢复"));
    }
}

/// 输出表这一拍**读的是谁**：`self` / `view` 玩家序号、字典里有哪些键、最终选了哪个。
///
/// `view` 来自 `AutoChessObModel.m_playerViewIndex@0x1C`（`DataCenter.obModel@0x118`）：
/// 切视角时它变、`self` 不变，两者不同就是「正在看队友」。
#[cfg(target_os = "windows")]
fn char_source_diag(h: w::Handle, center: usize) -> String {
    let me = w::rd_i32(h, center + 0x38).unwrap_or(0);
    let view = view_player_index(h, center);
    let mut keys: Vec<i32> = Vec::new();
    if let Some(model) = battle_status_model(h, center) {
        let dict = w::rd_u64(h, model + 0x20).unwrap_or(0) as usize;
        keys = dict_int_entries(h, dict, 8)
            .into_iter()
            .filter(|(_, v)| {
                w::class_name(h, class_of(h, *v)).as_deref() == Some("SelfBattleRoundStatus")
            })
            .map(|(k, _)| k)
            .collect();
    }
    let pick = self_battle_status(h, center).map(|(_, k)| k.to_string()).unwrap_or_else(|| "-".into());
    let keys: Vec<String> = keys.iter().map(|k| k.to_string()).collect();
    format!("self={me} view={view} pick={pick} keys=[{}]", keys.join(","))
}

/// **每名干员的总输出**（`BattleLogger.BattleStats.charAdvancedStats`，实验性，ADR-0116 §6）。
///
/// `AutoChessDataCenter → SelfBattleRoundStatus → Scheduler → BattleController → BattleLogger
/// → BattleStats.charAdvancedStats`（`ListDict<string charId, CharAdvancedStats>`）
/// → `outputDamageTotal@0x20`。这是**打所有敌人**的总输出，不分首领。
#[cfg(target_os = "windows")]
fn read_char_output(h: w::Handle, center: usize) -> Vec<LiveCharOutput> {
    let Some(lg) = battle_logger(h, center) else { return Vec::new() };
    char_output_of_logger(h, lg)
}

/// **击杀 / 漏怪 / 遭遇**（`BattleStats.enemyStats`，`ListCounterPool<EnemyStatKey>`）。
///
/// ```text
/// EnemyStatKey { string enemyId @0x0; CounterType counterType @0x8; bool isInvalidKilled @0xC }
/// KeyValuePair<EnemyStatKey,int>  →  元素步长 0x18（键 0x10 + 计数 @0x10 + padding 4）
/// CounterType: HP_ZERO=0 打死 · FALLDOWN=1 · REACH_EXIT=2 漏 · ENCOUNTER=3 · DEADLIKE_REACH_EXIT=4
/// ```
///
/// 这是**权威的击杀来源**：`BattleStats.killedEnemiesCnt@0x10` 在卫戍模式里从不写（实测恒 0），
/// 而这批计数器是客户端自己按「敌人 × 事件」记的，回合内累加、换回合清表。
/// `isInvalidKilled` 为真的那几条不算击杀（客户端自己标的无效击杀）。
///
/// 返回 `(击杀, 漏怪, 遭遇, 明细)`；明细只留前 64 条，给日志用。
#[cfg(target_os = "windows")]
fn read_enemy_counters(
    h: w::Handle,
    lg: usize,
) -> Option<(i32, i32, i32, Vec<(String, i32, bool, i32)>)> {
    let stats = w::rd_u64(h, lg + 0x30).unwrap_or(0) as usize;
    if stats == 0 {
        return None;
    }
    let lp = w::rd_u64(h, stats + 0x20).unwrap_or(0) as usize;
    if lp == 0 {
        return None;
    }
    let n = w::rd_i32(h, lp + 0x18)?;
    if !(0..=4096).contains(&n) {
        return None;
    }
    let items = w::rd_u64(h, lp + 0x10)? as usize;
    if items == 0 {
        return None;
    }
    let (mut kills, mut escapes, mut enc) = (0i32, 0i32, 0i32);
    let mut rows: Vec<(String, i32, bool, i32)> = Vec::new();
    for i in 0..(n as usize).min(4096) {
        let e = items + 0x20 + i * 0x18;
        let Some(kp) = w::rd_u64(h, e) else { continue };
        let Some(id) = read_str(h, kp) else { continue };
        if !id.starts_with("enemy_") {
            continue;
        }
        let ty = w::rd_i32(h, e + 8).unwrap_or(-1);
        let bad = w::rd_i32(h, e + 0xC).unwrap_or(0) != 0;
        let cnt = w::rd_i32(h, e + 0x10).unwrap_or(0);
        match ty {
            0 if !bad => kills += cnt,
            2 => escapes += cnt,
            3 => enc += cnt,
            _ => {}
        }
        if rows.len() < 64 {
            rows.push((id, ty, bad, cnt));
        }
    }
    Some((kills, escapes, enc, rows))
}

/// 把 [`read_enemy_counters`] 的结果写一行（每回合一次），顺便把 `killedEnemiesCnt@0x10`
/// 与 `totalDamage@0xBC` 一起打出来对账（ADR-0130）。
///
/// 同时摊开 `SelfBattleRoundStatus.enemyKilledInfos@0x28`（`List<BattleEnemyKilledInfo>`，
/// `{enemyInstId@0, attackerInstId@4, damageSrc@8}`，步长 0xC）—— 这是**逐次击杀**的记录，
/// 按 `attackerInstId` 分组就是「棋子击杀榜」的原料（ADR-0130 §4）。
#[cfg(target_os = "windows")]
fn log_enemy_counters(
    app: &tauri::AppHandle,
    round: i32,
    h: w::Handle,
    st_addr: usize,
    killed_cnt: i32,
    total_dmg: f32,
    r: &(i32, i32, i32, Vec<(String, i32, bool, i32)>),
    // `SelfBattleRoundStatus` 的自战三兄弟：`(应出, 已杀, 已漏)`
    self_tri: (i32, i32, i32),
    // 这一拍是不是结算阶段（`state` 5~7）：是就再补一行收口
    settle: bool,
) {
    let (kills, escapes, enc, rows) = r;
    let (killed_n, attackers, srcs, first) = read_killed_infos(h, st_addr);
    // 有数据就先写一行（round 变 / 新出现击杀记录），结算那一拍再补一行收口。
    // 旧写法一进回合就 latch，结果写下来的永远是「第一拍」那份空表（2026-12-08 18:xx）。
    let body = format!(
        "[enemystats] R{round} n={} kills={kills} escapes={escapes} enc={enc} killedCnt@0x10={killed_cnt} totalDmg={total_dmg:.0} self={}/{}/{} | killedInfos={killed_n} attackers={} srcs={srcs:?} first=[{}] | {}",
        rows.len(),
        self_tri.1,
        self_tri.0,
        self_tri.2,
        attackers.len(),
        first.join(" "),
        rows.iter()
            .take(8)
            .map(|(id, ty, bad, cnt)| format!("{id}:{ty}{}:{cnt}", if *bad { "!" } else { "" }))
            .collect::<Vec<_>>()
            .join(" ")
    );
    {
        static GATE: Mutex<(i32, bool, bool)> = Mutex::new((-1, false, false));
        let mut g = GATE.lock().unwrap_or_else(|e| e.into_inner());
        if g.0 != round {
            *g = (round, false, false);
        }
        let has_data = killed_n > 0 || !rows.is_empty();
        if has_data && !g.1 {
            g.1 = true;
            crate::log_line(app, &format!("{body} [数据]"));
        } else if settle && !g.2 {
            g.2 = true;
            crate::log_line(app, &format!("{body} [结算]"));
        }
    }
}

/// 摊开 `enemyKilledInfos@0x28`：`(条数, 不同 attackerInstId 数, 伤害源分布, 前 6 条)`。
#[cfg(target_os = "windows")]
fn read_killed_infos(
    h: w::Handle,
    st_addr: usize,
) -> (i32, Vec<i32>, std::collections::BTreeMap<i32, i32>, Vec<String>) {
    let mut attackers: Vec<i32> = Vec::new();
    let mut srcs: std::collections::BTreeMap<i32, i32> = std::collections::BTreeMap::new();
    let mut first: Vec<String> = Vec::new();
    let mut killed_n = 0;
    if st_addr != 0 {
        let lp = w::rd_u64(h, st_addr + 0x28).unwrap_or(0) as usize;
        if lp != 0 {
            let n = w::rd_i32(h, lp + 0x18).unwrap_or(0).clamp(0, 4096);
            let items = w::rd_u64(h, lp + 0x10).unwrap_or(0) as usize;
            killed_n = n;
            if items != 0 {
                for i in 0..n as usize {
                    let e = items + 0x20 + i * 0xC;
                    let en = w::rd_i32(h, e).unwrap_or(-1);
                    let at = w::rd_i32(h, e + 4).unwrap_or(-1);
                    let src = w::rd_i32(h, e + 8).unwrap_or(-1);
                    *srcs.entry(src).or_insert(0) += 1;
                    if !attackers.contains(&at) {
                        attackers.push(at);
                    }
                    if first.len() < 6 {
                        first.push(format!("{en}:{at}:{src}"));
                    }
                }
            }
        }
    }
    (killed_n, attackers, srcs, first)
}

/// **`CharAdvancedStats` 里除总输出之外还有哪些格**（ADR-0129 的取证探针）。
///
/// 结构来自 il2cpp dump（`BattleLogger.BattleStats.CharAdvancedStats`，TypeDefIndex 10181）：
///
/// ```text
/// +0x10 Vector2 outputDamageRange        单次输出 min/max
/// +0x18 Vector2 inputDamageRange         单次承受 min/max
/// +0x20 float   outputDamageTotal        ← 已在用
/// +0x28 List<float> outputElementDamageTotal   按元素分桶
/// +0x30 List<int>   outputEpBreakCnt           元素破坏次数
/// +0x38 List<float> outputDamageByTypeTotal    按伤害类型分桶（物理/法术/真实）
/// +0x40 List<CharacterSnapshot> snapshots      属性快照（反作弊）
/// ```
///
/// dump 是旧构建（ADR-0041），只有 `+0x20` 在活内存上证过；所以这里把原始字也一起打出来 ——
/// 下一局打完照着看就知道上面这些偏移在这版客户端对不对得上。每回合只写一行。
#[cfg(target_os = "windows")]
fn log_char_advanced(app: &tauri::AppHandle, round: i32, h: w::Handle, center: usize) {
    // **节流在写完之后**：每回合第一拍往往战斗还没开始、`charAdvancedStats` 还是空表，
    // 以前一进来就把回合号记上，于是整回合都不再尝试（2026-12-08 18:xx 那局一行都没写出来）。
    static LAST_ROUND: Mutex<i32> = Mutex::new(-1);
    {
        let g = LAST_ROUND.lock().unwrap_or_else(|e| e.into_inner());
        if *g == round {
            return;
        }
    }
    let Some(lg) = battle_logger(h, center) else { return };
    let stats = w::rd_u64(h, lg + 0x30).unwrap_or(0) as usize;
    if stats == 0 {
        return;
    }
    let lp = w::rd_u64(h, stats + 0x30).unwrap_or(0);
    // 挑输出最高的那条来摊开（其余条目同构）
    let mut best: Option<(String, usize, f32)> = None;
    for (k, v) in list_dict_str_pairs(h, lp, 128) {
        if !k.starts_with("char_") {
            continue;
        }
        let t = rd_f32(h, v as usize + 0x20).unwrap_or(0.0).abs();
        if t <= 0.5 {
            // 刚开战那几拍整张表都在、但每条的累计还是 0 —— 这不是「有数据」，别拿它当样本
            continue;
        }
        if best.as_ref().map(|b| t > b.2).unwrap_or(true) {
            best = Some((k, v as usize, t));
        }
    }
    let Some((key, val, total)) = best else { return };
    let f = |o: usize| rd_f32(h, val + o).unwrap_or(f32::NAN);
    // `List<T>`：`_items@0x10`（那一层的数组对象）/ `_size@0x18`，值类型元素内联在 `数组对象 + 0x20`。
    // ⚠️ 这里必须**先解一次 `_items`**：直接拿 List 对象 + 0x20 去读，读的是对象自己后面那几格
    // （分配器 / 相邻对象的头），出来就是每行都一样的常量垃圾 —— 2026-12-08 那批「elem / type
    // 全 0 或 1.5982424e27」的结论就是这么来的（ADR-0135）。
    let list_size = |o: usize| -> i32 {
        let lp = w::rd_u64(h, val + o).unwrap_or(0) as usize;
        if lp == 0 { 0 } else { w::rd_i32(h, lp + 0x18).unwrap_or(-1) }
    };
    let list_data = |o: usize| -> usize {
        let lp = w::rd_u64(h, val + o).unwrap_or(0) as usize;
        if lp == 0 {
            0
        } else {
            w::rd_u64(h, lp + 0x10).unwrap_or(0) as usize
        }
    };
    let list_f32 = |o: usize, n: i32| -> Vec<f32> {
        let arr = list_data(o);
        if arr == 0 || n <= 0 {
            return Vec::new();
        }
        (0..n.min(8))
            .map(|i| rd_f32(h, arr + 0x20 + i as usize * 4).unwrap_or(f32::NAN))
            .collect()
    };
    let list_i32 = |o: usize, n: i32| -> Vec<i32> {
        let arr = list_data(o);
        if arr == 0 || n <= 0 {
            return Vec::new();
        }
        (0..n.min(8))
            .map(|i| w::rd_i32(h, arr + 0x20 + i as usize * 4).unwrap_or(-1))
            .collect()
    };
    let (ne, nep, nt, ns) = (list_size(0x28), list_size(0x30), list_size(0x38), list_size(0x40));
    let words: Vec<String> = (0x10..=0x48)
        .step_by(4)
        .map(|o| format!("{o:#x}={:#x}", w::rd_i32(h, val + o).unwrap_or(0)))
        .collect();
    crate::log_line(
        app,
        &format!(
            "[charadv] R{round} {key} total={total:.0} out=[{:.0},{:.0}] in=[{:.0},{:.0}] elem={ne}:{:?} ep={nep}:{:?} type={nt}:{:?} snaps={ns} words=[{}]",
            f(0x10),
            f(0x14),
            f(0x18),
            f(0x1C),
            list_f32(0x28, ne),
            list_i32(0x30, nep),
            list_f32(0x38, nt),
            words.join(" ")
        ),
    );
    *LAST_ROUND.lock().unwrap_or_else(|e| e.into_inner()) = round;
}

/// `Torappu.Battle.DamageType` 的槽数（`NONE / PHYSICAL / MAGICAL / PURE / HEAL / ELEMENT`）。
///
/// 客户端把每名干员的累计伤害按这个枚举的顺序累进同一个 `List<float>`
/// （`charAdvancedStats.outputDamageByTypeTotal@0x38`，ADR-0136），所以**下标就是枚举值**。
#[cfg(target_os = "windows")]
const DAMAGE_TYPE_SLOTS: usize = 6;

/// 读一个 il2cpp `List<float>` 的前 `n` 个元素（`obj + off` 是那个 `List` 字段）。
///
/// 值类型元素**内联在 `_items + 0x20`**：`List` 对象 `+0x10` 才是那个数组对象，必须先解一次；
/// 直接拿 `List + 0x20` 读出来的是相邻对象的字节（ADR-0135）。
#[cfg(target_os = "windows")]
fn list_f32_of(h: w::Handle, obj: usize, off: usize, n: usize) -> Vec<f32> {
    crate::memread::list_f32_of(&LiveMem(h), obj, off, n)
}

/// **单次最高的一击**（`CharAdvancedStats.outputDamageRange@0x10`，`Vector2` 两个 `f32`）。
///
/// 客户端把一次战斗里最大的一次输出记成 `Vector2(min, max)`：伤害按掉血的符号约定是负数，
/// 所以实测都是 `[-912, 0]`；治疗那种正向峰值会落在 `max`。两边各自取绝对值再取大的，
/// 「最大的一次」就不依赖符号约定。读数不合理（`NaN` / 大得不像话）就当没读到（`0`）。
#[cfg(target_os = "windows")]
fn peak_of(h: w::Handle, val: usize) -> f64 {
    let a = f64::from(rd_f32(h, val + 0x10).unwrap_or(f32::NAN).abs());
    let b = f64::from(rd_f32(h, val + 0x14).unwrap_or(f32::NAN).abs());
    let peak = if a.is_finite() { a } else { 0.0 }.max(if b.is_finite() { b } else { 0.0 });
    if peak > 0.0 && peak < 1e10 {
        peak
    } else {
        0.0
    }
}

/// `token_10009_weedy_cannon` → `Some("weedy")`：召唤物键里带着**召唤者的代号**。
///
/// 游戏就是按 `token_<数字>_<召唤者代号>_<种类>` 起名的（同一套约定也用来给漏怪里的召唤物
/// 反查名字，ADR-0153）；`trap_*`（道具 / 装置）没有召唤者代号 → `None`。
///
/// 例：`token_10009_weedy_cannon` → `weedy`、`token_10037_mitm_trshrb` → `mitm`、
/// `trap_1132_acarm132` → `None`。
fn token_owner_code(key: &str) -> Option<&str> {
    let rest = key.strip_prefix("token_")?;
    let rest = rest.split_once('_')?.1; // 去掉开头那一段数字
    let code = rest.split('_').next().unwrap_or("");
    (!code.is_empty()).then_some(code)
}

/// `char_400_weedy` → `weedy`：干员键的**代号**，用来和召唤物键里的代号对。
fn char_code(char_id: &str) -> &str {
    char_id.rsplit('_').next().unwrap_or(char_id)
}

/// 把召唤物的分桶并进干员行（长度不够就补 0；两边都空就还是空）。
fn merge_by_type(dst: &mut Vec<f32>, src: &[f32]) {
    if src.is_empty() {
        return;
    }
    if dst.len() < src.len() {
        dst.resize(src.len(), 0.0);
    }
    for (i, v) in src.iter().enumerate() {
        if v.is_finite() {
            dst[i] += *v;
        }
    }
}

/// 从一个已经认好的 `BattleLogger` 读 `charAdvancedStats`（[`read_char_output`] 的实体）。
///
/// **`token_*` / `trap_*` 不再整行丢掉**（ADR-0203）：召唤物（温蒂水炮、迷迭香垃圾桶…）和
/// 装置各占一行、键不是干员，以前被 `!key.starts_with("char_")` 直接跳过，于是「我方合计」
/// 少了这一截。现在按 `token_<数字>_<代号>_` 把召唤物并回**召唤者**那一行（`summon` 里单独留一份），
/// 认不出归属的（如 `trap_*`）自己占一行、由前端标成「召唤物 / 道具」。
///
/// ⚠️ 这一格仍然是**客户端自己那份统计**，不是游戏榜单：2026-12-13 那局艾丽妮对领袖 622.8w、
/// 这份表只有 429.4w —— 差的不是召唤物（实测整表只有 `char_*`），是榜单口径里另算的伤害。
/// 可判读的伊比利亚回合全部「表 < 榜」、非伊比利亚回合全部「表 > 榜」（ADR-0203 §5）；
/// `[outgap]` / `[charraw]` 就是给这件事对账用的。
///
/// 为什么会少（ADR-0204 §2/§3）：
/// 这张表只在「一份伤害落到实体上」那一拍写，且只统计**来源是己方干员**的伤害；
/// 召唤物 / 装置 / 环境 / 持续伤害一个键都不会建。
/// 客户端没有第二本账能补；榜单前三由服务端算，拿不到第四名。
#[cfg(target_os = "windows")]
fn char_output_of_logger(h: w::Handle, lg: usize) -> Vec<LiveCharOutput> {
    let stats = w::rd_u64(h, lg + 0x30).unwrap_or(0) as usize;
    if stats == 0 {
        return Vec::new();
    }
    let lp = w::rd_u64(h, stats + 0x30).unwrap_or(0);
    let mut chars: Vec<LiveCharOutput> = Vec::new();
    let mut others: Vec<(String, f64, f64, Vec<f32>)> = Vec::new();
    for (key, val) in list_dict_str_pairs(h, lp, 128) {
        // 客户端这一格存的是**负数**（掉血的符号约定），取绝对值才是「输出」。
        let raw = rd_f32(h, val as usize + 0x20).unwrap_or(f32::NAN);
        let dmg = f64::from(raw.abs());
        if !(dmg.is_finite() && dmg > 0.0 && dmg < 1e10) {
            continue;
        }
        let peak = peak_of(h, val as usize);
        let by_type = list_f32_of(h, val as usize, 0x38, DAMAGE_TYPE_SLOTS);
        if key.starts_with("char_") {
            chars.push(LiveCharOutput {
                char_id: key,
                damage: dmg,
                max_hit: peak,
                by_type,
                summon: 0.0,
            });
        } else {
            others.push((key, dmg, peak, by_type));
        }
    }
    // 召唤物 / 装置：先按代号**精确**认领，再退一步按前缀唯一匹配
    // （`weedy` 对 `weedy2` 这种改版后缀；只在前缀只命中一个干员时才认，避免瞎并）。
    for (key, dmg, peak, by_type) in others {
        let exact = token_owner_code(&key).and_then(|c| {
            chars
                .iter()
                .position(|r| char_code(&r.char_id) == c)
        });
        let owner = exact.or_else(|| {
            let c = token_owner_code(&key)?;
            let mut hit = chars.iter().enumerate().filter(|(_, r)| {
                let cc = char_code(&r.char_id);
                cc.starts_with(c) || c.starts_with(cc)
            });
            let first = hit.next().map(|(i, _)| i);
            // 只认「唯一命中」：两个候选都像就不猜
            if hit.next().is_none() {
                first
            } else {
                None
            }
        });
        match owner {
            Some(i) => {
                chars[i].damage += dmg;
                chars[i].summon += dmg;
                merge_by_type(&mut chars[i].by_type, &by_type);
            }
            // 认不出归属（`trap_*` 装备、或召唤者这一拍不在表里）→ 自己一行，
            // 前端按 `token_` / `trap_` 前缀给它一个「召唤物 / 道具」的名字。
            None => chars.push(LiveCharOutput {
                char_id: key,
                damage: dmg,
                max_hit: peak,
                by_type,
                summon: dmg,
            }),
        }
    }
    chars.sort_by(|a, b| b.damage.partial_cmp(&a.damage).unwrap_or(std::cmp::Ordering::Equal));
    chars
}

/// **每名干员总输出**（实验性）写一行 [`bossout`] 日志：有数据才写，5 s 节流。
///
/// 2026-12-13 起：**整张表都打**（不再只取前 8 行），召唤物并进干员行的部分单独标 `+召`，
/// 卡头写合计 —— 和 `[bossdmg]` 的「我榜」并排看，一眼就知道这一拍差多少（ADR-0203）。
#[cfg(target_os = "windows")]
fn log_char_output(app: &tauri::AppHandle, round: i32, rows: &[LiveCharOutput]) {
    if rows.is_empty() {
        return;
    }
    static LAST: Mutex<Option<(i32, Instant)>> = Mutex::new(None);
    let now = Instant::now();
    {
        let mut g = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((r, at)) = *g {
            if r == round && now.duration_since(at) < Duration::from_secs(5) {
                return;
            }
        }
        *g = Some((round, now));
    }
    let total: f64 = rows.iter().map(|r| r.damage).sum();
    let body: Vec<String> = rows
        .iter()
        .map(|r| {
            let summon = if r.summon > 0.0 {
                format!("+召{:.0}", r.summon)
            } else {
                String::new()
            };
            format!("{}={:.0}/{:.0}{}", r.char_id, r.damage, r.max_hit, summon)
        })
        .collect();
    crate::log_line(
        app,
        &format!(
            "[bossout] R{round} n={} 合计={total:.0} | {}",
            rows.len(),
            body.join(" · ")
        ),
    );
}

/// **整张 `charAdvancedStats` 原样摊开**（ADR-0203）：键 + 总输出，**一条都不筛**。
///
/// 输出卡画的是「并完召唤物之后的干员行」，看不到原键；这条日志是唯一能回答
/// 「`token_*` / `trap_*` 各是多少、有没有没认到 owner 的」的东西。只在首领战（R14/R15）
/// 里写，5 s 节流 —— 一局几十行。
#[cfg(target_os = "windows")]
fn log_char_raw(app: &tauri::AppHandle, round: i32, h: w::Handle, center: usize) {
    static LAST: Mutex<Option<(i32, Instant)>> = Mutex::new(None);
    let now = Instant::now();
    {
        let mut g = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((r, at)) = *g {
            if r == round && now.duration_since(at) < Duration::from_secs(5) {
                return;
            }
        }
        *g = Some((round, now));
    }
    let Some(lg) = battle_logger(h, center) else { return };
    let stats = w::rd_u64(h, lg + 0x30).unwrap_or(0) as usize;
    if stats == 0 {
        return;
    }
    let lp = w::rd_u64(h, stats + 0x30).unwrap_or(0);
    let mut rows: Vec<(String, f64)> = Vec::new();
    for (key, val) in list_dict_str_pairs(h, lp, 128) {
        let raw = rd_f32(h, val as usize + 0x20).unwrap_or(f32::NAN);
        let dmg = f64::from(raw.abs());
        if dmg.is_finite() && dmg > 0.5 {
            rows.push((key, dmg));
        }
    }
    rows.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let body: Vec<String> = rows
        .iter()
        .map(|(k, d)| {
            let tag = if k.starts_with("char_") {
                ""
            } else if token_owner_code(k).is_some() {
                "召"
            } else if k.starts_with("trap_") {
                "具"
            } else {
                "?"
            };
            format!("{tag}{k}={d:.0}")
        })
        .collect();
    crate::log_line(
        app,
        &format!("[charraw] R{round} n={} | {}", rows.len(), body.join(" · ")),
    );
}

/// **输出表 vs 游戏榜单**（ADR-0203）：同一拍里「我方表合计」和「榜单上我自己那几行」并排写。
///
/// **判读：差正常为负** —— 表是「打所有敌人」、还多出没进前三的棋子；榜只是自己那几行
/// **对领袖**伤害。差**转正**才异常（表反而比榜少），说明那局有客户端表没记的伤害来源。
///
/// 2026-12-13 三局对照：16:20（伊比利亚 7 层）R15 表 6,193,444、艾丽妮一个人的榜行
/// 6,228,336，差转正；18:50（无伊比利亚）R15 表 9,464,300 / 榜 4,604,668（差 -486w），
/// 回到正常形态；19:53（伊比利亚 6 层）R14 表 2,138,335 / 榜 3,295,804（差 +116w）**再次转正**，
/// 而整表只有 `char_*`、蓝毒的法术桶只 14% —— 缺口不在客户端表里任何一格。
///
/// ⚠️ **判读前提：我方那行得还在动**。榜单只留前三：掉出去之后行会先冻结、再整行消失
/// （19:53 的 R15 就是这样），那之后写 `差=—`，不给「正常 / 异常」的结论。
#[cfg(target_os = "windows")]
fn log_output_gap(
    app: &tauri::AppHandle,
    round: i32,
    state: i32,
    self_idx: i32,
    rows: &[LiveCharOutput],
    boss: &[LiveBossDamageRow],
) {
    if boss.is_empty() {
        return;
    }
    static LAST: Mutex<Option<(i32, i32, Instant)>> = Mutex::new(None);
    let now = Instant::now();
    {
        let mut g = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((r, s, at)) = *g {
            if r == round && s == state && now.duration_since(at) < Duration::from_secs(5) {
                return;
            }
        }
        *g = Some((round, state, now));
    }
    let table: f64 = rows.iter().map(|r| r.damage).sum();
    let mine: i64 = boss
        .iter()
        .filter(|r| r.uid == self_idx)
        .map(|r| r.damage)
        .sum();
    let mine_n = boss.iter().filter(|r| r.uid == self_idx).count();
    // **我方那行还在不在动**（ADR-0203 §4.2）：榜单只维护前三，掉出去之后行会先冻结、再整行消失
    // （2026-12-13 19:53 的 R15：723,676 连续六拍不变，然后整行没了，而表还在涨）。
    // 那之后的「差」是拿一张冻结的榜去比，不能再判正常 / 异常 —— 这里直接标出来。
    let frozen = {
        static LAST_MINE: Mutex<Option<(i32, i64, Instant)>> = Mutex::new(None);
        let mut g = LAST_MINE.lock().unwrap_or_else(|e| e.into_inner());
        match *g {
            Some((r, m, at)) if r == round && m == mine && mine > 0 => {
                now.duration_since(at).as_secs()
            }
            _ => {
                *g = Some((round, mine, now));
                0
            }
        }
    };
    let verdict = if mine_n == 0 {
        "差=—（我方不在榜：榜单只留前三，这之后不可比）".to_string()
    } else if frozen >= 15 {
        format!("差=—（我方行已 {frozen}s 没动：被挤出前三后冻结，别拿来比）")
    } else {
        format!("差={:.0}（正=表比榜少，正常为负）", mine as f64 - table)
    };
    crate::log_line(
        app,
        &format!(
            "[outgap] R{round} self=P{self_idx} 表合计={table:.0}（{} 行）我榜={mine}（{mine_n} 行）{verdict}",
            rows.len()
        ),
    );
}

/// **逐事件日志**（`BattleVerboseRecorder`）—— 「全量输出」的唯一来源（ADR-0116 §6）。
///
/// 链：`BattleLogger +0x38` → `BattleVerboseRecorder +0x10` → `List<LogItem>`（**内联结构体**）。
/// 每条 `LogItem`（09-24 dump，步长 0x50）：
/// `type@0x00`、`frameCnt@0x04`、`source.type@0x08`、`source.key@0x10`、`source.uniqueId@0x18`、
/// `target.type@0x20`、`target.key@0x28`、`target.uniqueId@0x30`、
/// `modifier.realDelta@0x38`、`modifier.afterValue@0x3C`、`extraData@0x40`、`extraData2@0x48`。
///
/// **别读 `m_logs@0x20`**：那是 `BattleLogger.LogItem`（`timestamp / signiture / op / direction /
/// pos / extraInfo`）——玩家操作流水，压根没有 `type` 字段。之前读出来的 `t15 6553710:→0:`
/// 就是把 float 时间戳当成枚举了（12-07 06:0x 这局 `m_logs=31` 但全是垃圾值，就是这条）。
#[cfg(target_os = "windows")]
fn verbose_recorder(h: w::Handle, lg: usize) -> Option<usize> {
    // `m_verboseRecorder` 在 2.8.01 里仍是 +0x38（BattleLogger 的最后一格实例字段），
    // 后面几格只是兜底。2026-12-08 整局 57 次 `[bcprobe] detail=-2` 说明**这一版多人局里 recorder
    // 根本没建**（偏移没错，`_CreateVerboseRecorder` 没被调）—— 别再把它当偏移问题查。
    for off in [0x38usize, 0x30, 0x40, 0x48, 0x28] {
        let p = w::rd_u64(h, lg + off).unwrap_or(0) as usize;
        if p == 0 {
            continue;
        }
        if w::class_name(h, class_of(h, p)).as_deref() == Some("BattleVerboseRecorder") {
            return Some(p);
        }
    }
    None
}

/// `BattleVerboseRecorder.m_detailLogs` 的 `_items` 数组与条数。
///
/// 类字段偏移同样按「`_size` ≤ 数组 `max_length` 且 ≤ 400 万」自检，试几格取第一个自洽的。
#[cfg(target_os = "windows")]
fn detail_logs(h: w::Handle, lg: usize) -> Option<(usize, usize, usize)> {
    let vr = verbose_recorder(h, lg)?;
    for off in [0x10usize, 0x18, 0x20, 0x28] {
        let list = w::rd_u64(h, vr + off).unwrap_or(0) as usize;
        if list == 0 {
            continue;
        }
        let n = w::rd_i32(h, list + 0x18).unwrap_or(-1);
        if !(0..=4_000_000).contains(&n) {
            continue;
        }
        let arr = w::rd_u64(h, list + 0x10).unwrap_or(0) as usize;
        if arr == 0 {
            continue;
        }
        if w::rd_i32(h, arr + 0x18).unwrap_or(-1) < n {
            continue;
        }
        return Some((vr, arr, n as usize));
    }
    None
}

/// 一次伤害事件在内存里最少要读到的字节数（读到 `modifier` 为止）。
const DETAIL_ENTRY_BYTES: usize = 0x40;

/// 逐事件条目步长候选：09-24 的 `LogItem` 是 0x50（0x48 末字段后对齐 8）。
const DETAIL_STRIDES: [usize; 4] = [0x50, 0x48, 0x58, 0x60];

/// 一拍的批量读取量：1024 条 × 0x50 = 40 KB。
const DETAIL_CHUNK: usize = 1024;

/// 一拍最多消费多少条（首领战峰值几千条/秒，留够余量；剩下的下一拍接着读）。
const DETAIL_MAX_PER_POLL: usize = 8192;

fn le_u32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

fn le_i32(b: &[u8], o: usize) -> i32 {
    le_u32(b, o) as i32
}

fn le_f32(b: &[u8], o: usize) -> f32 {
    f32::from_bits(le_u32(b, o))
}

fn le_u64(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3], b[o + 4], b[o + 5], b[o + 6], b[o + 7]])
}

/// 这一条读出来像不像 `LogItem`：三个枚举值域 + `modifier` 是有限浮点。
fn detail_ok(b: &[u8], o: usize) -> bool {
    let ty = le_i32(b, o);
    let st = le_i32(b, o + 0x08);
    let tt = le_i32(b, o + 0x20);
    let d = le_f32(b, o + 0x38);
    let a = le_f32(b, o + 0x3C);
    (0..=21).contains(&ty)
        && (0..=4).contains(&st)
        && (0..=4).contains(&tt)
        && d.is_finite()
        && a.is_finite()
        && d.abs() < 1e9
}

/// 定步长（每个 recorder 只判一次）：拿**尾部** 16 条套各候选，取合法条数最多的那个。
static DETAIL_STRIDE: Mutex<Option<(usize, usize)>> = Mutex::new(None);

#[cfg(target_os = "windows")]
fn detail_stride(h: w::Handle, vr: usize, arr: usize, n: usize) -> usize {
    {
        let g = DETAIL_STRIDE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((v, s)) = *g {
            if v == vr {
                return s;
            }
        }
    }
    let mut best = DETAIL_STRIDES[0];
    let mut best_score = 0usize;
    let mut buf = [0u8; DETAIL_ENTRY_BYTES];
    let tail = n.min(16);
    for s in DETAIL_STRIDES {
        let mut score = 0usize;
        for i in (n - tail)..n {
            let a = arr + 0x20 + i * s;
            if let Some(rd) = w::read(h, a, &mut buf) {
                if rd >= DETAIL_ENTRY_BYTES && detail_ok(&buf, 0) {
                    score += 1;
                }
            }
        }
        if score > best_score {
            best_score = score;
            best = s;
        }
    }
    *DETAIL_STRIDE.lock().unwrap_or_else(|e| e.into_inner()) = Some((vr, best));
    best
}

/// **逐事件日志尾部抽样**（`[logprobe]` 用）：条数 + 最后几条。
///
/// 返回的第一项：`-1` = 没找到 `BattleLogger`，`-2` = 找到 logger 但没有 verbose recorder
/// （= 这个模式根本没开逐事件记录），`>=0` = 条目数。
#[cfg(target_os = "windows")]
fn read_detail_tail(h: w::Handle, center: usize, max: usize) -> (i32, Vec<String>) {
    let Some(lg) = battle_logger(h, center) else { return (-1, Vec::new()) };
    let Some((vr, arr, n)) = detail_logs(h, lg) else { return (-2, Vec::new()) };
    let s = detail_stride(h, vr, arr, n);
    let start = n.saturating_sub(max);
    let mut buf = [0u8; DETAIL_ENTRY_BYTES];
    let mut out = Vec::new();
    for i in start..n {
        let a = arr + 0x20 + i * s;
        let Some(rd) = w::read(h, a, &mut buf) else { continue };
        if rd < DETAIL_ENTRY_BYTES {
            continue;
        }
        let ty = le_i32(&buf, 0);
        let st = le_i32(&buf, 0x08);
        let src = w::rd_u64(h, a + 0x10).and_then(|p| read_str(h, p)).unwrap_or_default();
        let tt = le_i32(&buf, 0x20);
        let tgt = w::rd_u64(h, a + 0x28).and_then(|p| read_str(h, p)).unwrap_or_default();
        let d = le_f32(&buf, 0x38);
        out.push(format!("t{ty} {st}:{src}→{tt}:{tgt} {d:.0}"));
    }
    (n as i32, out)
}

/// 逐事件聚合状态（一场战斗一个 `BattleVerboseRecorder`；换 recorder / 条数回退就清零重来）。
#[derive(Default)]
struct LogAgg {
    logger: usize,
    recorder: usize,
    consumed: usize,
    pairs: std::collections::BTreeMap<(String, String), f64>,
    /// key 指针 → 字符串（每条事件两个 key，不缓存的话一拍就是上万次字符串读）
    keys: std::collections::HashMap<usize, Option<String>>,
}
static LOG_AGG: Mutex<Option<LogAgg>> = Mutex::new(None);

/// key 指针 → 字符串（带缓存；空结果也缓存，免得每拍重读同一个坏指针）。
#[cfg(target_os = "windows")]
fn key_of(
    h: w::Handle,
    cache: &mut std::collections::HashMap<usize, Option<String>>,
    p: usize,
) -> Option<String> {
    if p < 0x10000 {
        return None;
    }
    if let Some(v) = cache.get(&p) {
        return v.clone();
    }
    let v = read_str(h, p as u64);
    if cache.len() < 8192 {
        cache.insert(p, v.clone());
    }
    v
}

/// **按事件聚合**（`MODIFY_HP`）：把每条 `(source charId, target enemyId, |realDelta|)` 累起来 ——
/// 这是拿到「**所有**干员输出」的唯一路子（榜单只有前三）。
///
/// 一拍最多消费 [`DETAIL_MAX_PER_POLL`] 条（剩下的下一拍接着读），按 40 KB 一段批量读，
/// 避免「一条 6 次 `ReadProcessMemory`」把轮询拖垮。
/// 目标是不是首领不在这里判断：Rust 不知道本局首领的 enemyId，交给前端按 `bossEnemyMap` 对。
#[cfg(target_os = "windows")]
fn poll_log_pairs(h: w::Handle, center: usize) -> Vec<LiveDamagePair> {
    let Some(lg) = battle_logger(h, center) else { return Vec::new() };
    let Some((vr, arr, n)) = detail_logs(h, lg) else { return Vec::new() };
    if n == 0 {
        return Vec::new();
    }
    let stride = detail_stride(h, vr, arr, n);
    let mut guard = LOG_AGG.lock().unwrap_or_else(|e| e.into_inner());
    let reset = guard
        .as_ref()
        .map(|g| g.logger != lg || g.recorder != vr || n < g.consumed)
        .unwrap_or(true);
    if reset {
        *guard = Some(LogAgg { logger: lg, recorder: vr, ..Default::default() });
    }
    let g = guard.as_mut().unwrap();
    let start = g.consumed;
    let end = n.min(start + DETAIL_MAX_PER_POLL);
    if end > start {
        let mut chunk = vec![0u8; DETAIL_CHUNK * stride];
        let mut i = start;
        while i < end {
            let cnt_want = (end - i).min(DETAIL_CHUNK);
            let got = w::read(h, arr + 0x20 + i * stride, &mut chunk[..cnt_want * stride]).unwrap_or(0);
            let cnt = got / stride;
            if cnt == 0 {
                break;
            }
            for k in 0..cnt {
                let o = k * stride;
                // type 7 = MODIFY_HP；source 1 = CHARACTER；target 2 = ENEMY
                if le_i32(&chunk, o) != 7
                    || le_i32(&chunk, o + 0x08) != 1
                    || le_i32(&chunk, o + 0x20) != 2
                {
                    continue;
                }
                let d = le_f32(&chunk, o + 0x38);
                if !d.is_finite() || d.abs() > 1e9 || d == 0.0 {
                    continue;
                }
                let sp = le_u64(&chunk, o + 0x10) as usize;
                let tp = le_u64(&chunk, o + 0x28) as usize;
                let Some(src) = key_of(h, &mut g.keys, sp) else { continue };
                let Some(tgt) = key_of(h, &mut g.keys, tp) else { continue };
                if !src.starts_with("char_") || !tgt.starts_with("enemy_") {
                    continue;
                }
                // `realDelta` 对「掉血」一般是负数，取绝对值以免漏掉整批（符号约定见 [logprobe]）。
                *g.pairs.entry((src, tgt)).or_insert(0.0) += f64::from(d.abs());
            }
            i += cnt;
            if cnt < cnt_want {
                break;
            }
        }
        g.consumed = g.consumed.max(i);
    }
    g.pairs
        .iter()
        .map(|((s, t), d)| LiveDamagePair { source: s.clone(), target: t.clone(), damage: *d })
        .collect()
}

/// `[logagg]`：战斗阶段每 10 s 一行（条数 + 伤害最大的几对），用来确认逐事件聚合真的有数。
#[cfg(target_os = "windows")]
fn log_log_agg(app: &tauri::AppHandle, round: i32, pairs: &[LiveDamagePair]) {
    static LAST: Mutex<Option<(i32, Instant)>> = Mutex::new(None);
    let now = Instant::now();
    {
        let mut g = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((r, at)) = *g {
            if r == round && now.duration_since(at) < Duration::from_secs(10) {
                return;
            }
        }
        *g = Some((round, now));
    }
    let mut top: Vec<&LiveDamagePair> = pairs.iter().collect();
    top.sort_by(|a, b| b.damage.partial_cmp(&a.damage).unwrap_or(std::cmp::Ordering::Equal));
    let head: Vec<String> = top
        .iter()
        .take(5)
        .map(|p| format!("{}→{}={:.0}", p.source, p.target, p.damage))
        .collect();
    crate::log_line(
        app,
        &format!("[logagg] R{round} pairs={} | {}", pairs.len(), head.join(" · ")),
    );
}

/// `[logprobe]`：战斗阶段每 10 s 一行，摊「日志条数 + 最后几条」。
#[cfg(target_os = "windows")]
fn log_log_tail(app: &tauri::AppHandle, round: i32, n: i32, sample: &[String]) {
    static LAST: Mutex<Option<(i32, Instant)>> = Mutex::new(None);
    let now = Instant::now();
    {
        let mut g = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((r, at)) = *g {
            if r == round && now.duration_since(at) < Duration::from_secs(10) {
                return;
            }
        }
        *g = Some((round, now));
    }
    crate::log_line(
        app,
        &format!("[logprobe] R{round} detail={n} | {}", sample.join(" · ")),
    );
}

/// 诊断：把 `battle_logger` 那条链**每一步**摊成一行（读不到时才知道卡在哪）。
///
/// 2026-12-07 01:4x 那局 `[logprobe] m_logs=-1`（链没走通），但光看 -1 分不清是
/// 「没有 SelfBattleRoundStatus」「Scheduler 空」还是「BC 的 m_logger 不是 BattleLogger」。
#[cfg(target_os = "windows")]
fn battle_logger_diag(h: w::Handle, center: usize) -> String {
    let bs = w::rd_u64(h, center + 0xF0).unwrap_or(0) as usize;
    if bs == 0 {
        return "battleStatus=0".into();
    }
    let bsn = w::rd_u64(h, bs).and_then(|k| w::class_name(h, k)).unwrap_or_default();
    let dict = w::rd_u64(h, bs + 0x20).unwrap_or(0) as usize;
    if dict == 0 {
        return format!("battleStatus={bsn} dict=0");
    }
    let entries = w::rd_u64(h, dict + 0x18).unwrap_or(0) as usize;
    let count = w::rd_i32(h, dict + 0x20).unwrap_or(0);
    let mut parts = vec![format!("battleStatus={bsn} entries={} count={count}", if entries == 0 { "0" } else { "ok" })];
    let Some((v, key)) = self_battle_status(h, center) else {
        parts.push("pick=None（没命中自己那条）".into());
        return parts.join(" · ");
    };
    let vn = w::class_name(h, class_of(h, v)).unwrap_or_default();
    let s = w::rd_u64(h, v + 0x38).unwrap_or(0) as usize;
    let sn = if s == 0 { String::new() } else { w::class_name(h, class_of(h, s)).unwrap_or_default() };
    let bc = if s == 0 { 0 } else { w::rd_u64(h, s + 0x130).unwrap_or(0) as usize };
    let bcn = if bc == 0 { String::new() } else { w::class_name(h, class_of(h, bc)).unwrap_or_default() };
    let lg = if bc == 0 {
        0
    } else {
        [0xE0usize, 0xD8]
            .iter()
            .filter_map(|off| w::rd_u64(h, bc + off))
            .find(|p| {
                *p != 0
                    && w::class_name(h, class_of(h, *p as usize)).as_deref() == Some("BattleLogger")
            })
            .unwrap_or(0) as usize
    };
    let lgn = if lg == 0 { String::new() } else { w::class_name(h, class_of(h, lg)).unwrap_or_default() };
    let detail = if lg == 0 {
        -9
    } else {
        detail_logs(h, lg).map(|(_, _, n)| n as i32).unwrap_or(-2)
    };
    parts.push(format!(
        "pick={key}({vn}) sched={sn}@0x{s:X} bc={bcn}@0x{bc:X} logger={lgn}@0x{lg:X} detail={detail}"
    ));
    parts.join(" · ")
}

/// `[probe]`：对局链一拍一行的诊断（**不依赖 `bossDamageList`**，备战 / 战斗都打）。
///
/// 一次摊开五步：`AutoChessDataCenter` 类名 → `battleStatus` 模型 → 榜单条数 →
/// `BattleLogger` → `BattleVerboseRecorder` 条数 / `charAdvancedStats` 条数 /
/// `BattleStats.totalDamage@0xBC`。哪一步是 0，一眼就能看出来 —— 「没数据」和
/// 「断在第几跳」是两回事，之前只看得见前者。
#[cfg(target_os = "windows")]
fn match_probe(h: w::Handle, center: usize) -> String {
    let cname = w::rd_u64(h, center).and_then(|k| w::class_name(h, k)).unwrap_or_default();
    let model = battle_status_model(h, center);
    let boss_list = model.map(|m| w::rd_u64(h, m + 0x48).unwrap_or(0)).unwrap_or(0);
    let boss_rows = if boss_list == 0 { 0 } else { list_items(h, boss_list, 64).len() };
    let mut logger = 0usize;
    let mut detail: i32 = -2;
    let mut char_adv: i32 = 0;
    let mut total_dmg = 0.0f32;
    let mut head = String::new();
    if let Some(lg) = battle_logger(h, center) {
        logger = lg;
        detail = detail_logs(h, lg).map(|(_, _, n)| n as i32).unwrap_or(-2);
        let stats = w::rd_u64(h, lg + 0x30).unwrap_or(0) as usize;
        if stats != 0 {
            let lp = w::rd_u64(h, stats + 0x30).unwrap_or(0);
            char_adv = if lp == 0 { 0 } else { w::rd_i32(h, lp as usize + 0x18).unwrap_or(-1) };
            total_dmg = rd_f32(h, stats + 0xBC).unwrap_or(0.0);
            // 摊前 4 条 `charId=总输出`：键名长什么样、`outputDamageTotal@0x20` 读不读得出来，
            // 一行就能看出来（`[bossout]` 一直空，但这里看不到键就分不清是空表还是读错）。
            for (k, v) in list_dict_str_pairs(h, lp, 4) {
                let d = rd_f32(h, v as usize + 0x20).unwrap_or(f32::NAN);
                head.push_str(&format!(" {k}={d:.0}"));
            }
        }
    }
    format!(
        "center={cname}@0x{center:X} model={} bossRows={boss_rows} {} logger@0x{logger:X} \
         detail={detail} charAdv={char_adv} totalDmg={total_dmg:.0}{head}",
        model.map(|m| format!("0x{m:X}")).unwrap_or_else(|| "None".into()),
        char_source_diag(h, center),
    )
}

/// `[probe]` 行：10 s 节流。
#[cfg(target_os = "windows")]
fn log_match_probe(app: &tauri::AppHandle, round: i32, text: &str) {
    static LAST: Mutex<Option<(i32, Instant)>> = Mutex::new(None);
    let now = Instant::now();
    {
        let mut g = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((r, at)) = *g {
            if r == round && now.duration_since(at) < Duration::from_secs(10) {
                return;
            }
        }
        *g = Some((round, now));
    }
    crate::log_line(app, &format!("[probe] R{round} {text}"));
}

/// `[bcprobe]`：战斗阶段每 10 s 一行链诊断。
#[cfg(target_os = "windows")]
fn log_bc_diag(app: &tauri::AppHandle, round: i32, text: &str) {
    static LAST: Mutex<Option<(i32, Instant)>> = Mutex::new(None);
    let now = Instant::now();
    {
        let mut g = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((r, at)) = *g {
            if r == round && now.duration_since(at) < Duration::from_secs(10) {
                return;
            }
        }
        *g = Some((round, now));
    }
    crate::log_line(app, &format!("[bcprobe] R{round} {text}"));
}

fn read_self_chain(h: w::Handle, center: usize) -> Option<(i32, i32, i32)> {
    let model = battle_status_model(h, center)?;
    // 模型里 `selfBattleStatus` 的偏移实机与 dump 不一致（0x30 那格在备战 / 联防读到的是非指针），
    // 所以**按类名认**：把 0x10~0x60 每个槽当指针试，类名里含 `SelfBattleRoundStatus` 才算。
    for off in [0x30usize, 0x38, 0x40, 0x28, 0x18, 0x10, 0x20] {
        let st = w::rd_u64(h, model + off).unwrap_or(0) as usize;
        if st == 0 {
            continue;
        }
        let Some(name) = w::rd_u64(h, st).and_then(|k| w::class_name(h, k)) else {
            continue;
        };
        if !name.contains("SelfBattleRoundStatus") {
            continue;
        }
        let total = w::rd_i32(h, st + 0x10).unwrap_or(-1);
        let killed = w::rd_i32(h, st + 0x30).unwrap_or(-1);
        let escaped = w::rd_i32(h, st + 0x34).unwrap_or(-1);
        if !(0..=3000).contains(&total) || !(0..=3000).contains(&killed) || !(0..=3000).contains(&escaped)
        {
            continue;
        }
        return Some((total, killed, escaped));
    }
    None
}

/// 联防逐杀记录（`HelpBattleRoundStatus.killInfos` 的一条）。
///
/// `killed_by_player` 是游戏自己算的「哪个玩家击杀」；`owner` 是被击杀敌人的归属
/// （`enemyInfo.uidIndex`）；`damage_src` 3 = 游戏解不出攻击来源（无来源），此时
/// `killed_by_player` 可能退回敌人所在阵地的玩家。
#[cfg(any(target_os = "windows", test))]
#[derive(Clone, Debug, Default, PartialEq)]
struct HelpKill {
    killed_by_player: i32,
    owner: i32,
    enemy_inst: i32,
    enemy_id: String,
    token: bool,
    attacker_inst: i32,
    damage_src: i32,
}

/// 联防击杀探针的一行文本（纯格式化，离线对表用）。
#[cfg(any(target_os = "windows", test))]
fn help_kill_line(round: i32, k: &HelpKill) -> String {
    format!(
        "[helpkill] R{round} killedByPlayer=P{} attackerInst={} damageSrc={} | owner=P{} enemyInst={} enemy={}{}",
        k.killed_by_player,
        k.attacker_inst,
        k.damage_src,
        k.owner,
        k.enemy_inst,
        if k.enemy_id.is_empty() { "（未识别）" } else { k.enemy_id.as_str() },
        if k.token { " 召唤" } else { "" },
    )
}

/// 去重键：同一只怪只算一条。实例号没读到（≤0）时退回列表下标，宁可多记也不并错。
#[cfg(any(target_os = "windows", test))]
fn help_kill_key(idx: usize, k: &HelpKill) -> (i32, i32, i32, i32) {
    let id = if k.enemy_inst > 0 { k.enemy_inst } else { -(idx as i32) - 1 };
    (id, k.attacker_inst, k.killed_by_player, k.damage_src)
}

/// 联防状态对象（`AutoChessBattleStatusDataModel.helpBattleStatus`）。
#[cfg(target_os = "windows")]
fn help_battle_status_of(h: w::Handle, center: usize) -> Option<usize> {
    let model = battle_status_model(h, center)?;
    for off in [0x38usize, 0x18, 0x40, 0x30] {
        let cand = w::rd_u64(h, model + off).unwrap_or(0) as usize;
        if cand == 0 {
            continue;
        }
        if let Some(name) = w::rd_u64(h, cand).and_then(|k| w::class_name(h, k)) {
            if name.contains("HelpBattleRoundStatus") {
                return Some(cand);
            }
        }
    }
    None
}

/// **联防计数**（`helpBattleStatus`）：
/// `enemyCntInTotal@0x10` / `selfEnemyEscapedRemaining@0x14` /
/// `selfEnemyEscapedCntInHelpBattleState@0x18`。
///
/// 注意这三个不是自战那三个（自战在 `SelfBattleRoundStatus`），以前这里误用了 0x30 / 0x34。
/// 现在只给转储诊断用（HUD 的「漏 N」仍读 `helpBattleInfo.escapedEnemies`）。
#[cfg(target_os = "windows")]
fn read_help_chain(h: w::Handle, center: usize) -> Option<(i32, i32, i32)> {
    let st = help_battle_status_of(h, center)?;
    let total = w::rd_i32(h, st + 0x10)?;
    let rem = w::rd_i32(h, st + 0x14)?;
    let again = w::rd_i32(h, st + 0x18)?;
    if !(0..=3000).contains(&total) || !(0..=3000).contains(&rem) || !(0..=3000).contains(&again) {
        return None;
    }
    Some((total, rem, again))
}

/// 读 `killInfos@0x20` 的条数（列表 `_size@0x18`）。
#[cfg(target_os = "windows")]
fn help_kill_list_len(h: w::Handle, help_st: usize) -> usize {
    let lp = w::rd_u64(h, help_st + 0x20).unwrap_or(0) as usize;
    if lp == 0 {
        return 0;
    }
    w::rd_i32(h, lp + 0x18).unwrap_or(0).clamp(0, 8192) as usize
}

/// 读 `killInfos@0x20` 的 `[from, to)` 条。
///
/// 元素是 0x20 字节的内联结构体（不是对象引用）：
/// `killedByPlayer@0x00 · enemyInfo@0x08 · enemyInstId@0x10 · attackerInstId@0x14 · damageSrc@0x18`。
#[cfg(target_os = "windows")]
fn read_help_kills(h: w::Handle, help_st: usize, from: usize, to: usize) -> Vec<HelpKill> {
    let mut out = Vec::new();
    let lp = w::rd_u64(h, help_st + 0x20).unwrap_or(0) as usize;
    if lp == 0 {
        return out;
    }
    let items = w::rd_u64(h, lp + 0x10).unwrap_or(0) as usize;
    let size = w::rd_i32(h, lp + 0x18).unwrap_or(0).clamp(0, 8192) as usize;
    if items == 0 {
        return out;
    }
    let to = to.min(size);
    if from >= to {
        return out;
    }
    for i in from..to {
        let e = items + 0x20 + i * 0x20;
        let enemy_info = w::rd_u64(h, e + 0x08).unwrap_or(0) as usize;
        let (owner, enemy_id, token) = if enemy_info != 0 {
            (
                w::rd_i32(h, enemy_info + 0x28).unwrap_or(0),
                w::rd_u64(h, enemy_info + 0x18)
                    .and_then(|p| read_str(h, p))
                    .unwrap_or_default(),
                w::rd_i32(h, enemy_info + 0x2C).unwrap_or(0) != 0,
            )
        } else {
            (0, String::new(), false)
        };
        out.push(HelpKill {
            killed_by_player: w::rd_i32(h, e).unwrap_or(0),
            owner,
            enemy_inst: w::rd_i32(h, e + 0x10).unwrap_or(0),
            enemy_id,
            token,
            attacker_inst: w::rd_i32(h, e + 0x14).unwrap_or(0),
            damage_src: w::rd_i32(h, e + 0x18).unwrap_or(0),
        });
    }
    out
}

/// 联防击杀探针的上一拍状态（ADR-0217）。
#[cfg(target_os = "windows")]
struct HelpKillProbe {
    round: i32,
    help_st: usize,
    seen: usize,
    keys: std::collections::BTreeSet<(i32, i32, i32, i32)>,
    last_counts: (i32, i32, i32, i32),
    last_state: i32,
}

#[cfg(target_os = "windows")]
impl Default for HelpKillProbe {
    fn default() -> Self {
        Self {
            round: 0,
            help_st: 0,
            seen: 0,
            keys: std::collections::BTreeSet::new(),
            last_counts: (-1, -1, -1, -1),
            last_state: -1,
        }
    }
}

/// **联防击杀只读探针**（ADR-0217）：把 `helpBattleStatus` 的计数与 `killInfos` 逐条写进 `app.log`。
///
/// 只在内容变化时写：列表一长就只读新增的那几条；每拍都读的只有 3 个计数和列表长度。
/// 不改界面、不改对局记录；`killInfos` 是本地累计表，等实机确认后再决定怎么落档。
#[cfg(target_os = "windows")]
fn probe_help_kills(app: &tauri::AppHandle, h: w::Handle, center: usize, round: i32, state: i32) {
    static LAST: Mutex<Option<HelpKillProbe>> = Mutex::new(None);
    if !(1..=15).contains(&round) {
        return;
    }
    let Some(help_st) = help_battle_status_of(h, center) else {
        return;
    };
    let total = w::rd_i32(h, help_st + 0x10).unwrap_or(-1);
    let rem = w::rd_i32(h, help_st + 0x14).unwrap_or(-1);
    let again = w::rd_i32(h, help_st + 0x18).unwrap_or(-1);
    if !(0..=3000).contains(&total) || !(0..=3000).contains(&rem) || !(0..=3000).contains(&again) {
        return;
    }
    let len = help_kill_list_len(h, help_st);
    let mut lines: Vec<String> = Vec::new();
    {
        let mut g = LAST.lock().unwrap_or_else(|e| e.into_inner());
        let p = g.get_or_insert_with(HelpKillProbe::default);
        // 新的联防（进入 state=5）/ 换对象 / 列表被清空重填：从头看。
        // 只换回合、旧数据还挂着时不清 —— 否则会把上一场最后一份清单按新回合重发一遍。
        let entering = state == 5 && p.last_state != 5;
        if p.help_st != help_st || len < p.seen || entering {
            p.help_st = help_st;
            p.seen = 0;
            p.keys.clear();
            p.last_counts = (-1, -1, -1, -1);
        }
        p.round = round;
        let counts = (total, rem, again, len as i32);
        if p.last_counts != counts {
            lines.push(format!(
                "[helpkill] R{round} state={state} pool={total} selfRem={rem} selfAgain={again} kills={len}"
            ));
            p.last_counts = counts;
        }
        if len > p.seen {
            let new = read_help_kills(h, help_st, p.seen, len);
            for (i, k) in (p.seen..len).zip(new.into_iter()) {
                if p.keys.insert(help_kill_key(i, &k)) {
                    lines.push(help_kill_line(round, &k));
                }
            }
            p.seen = len;
        }
        if p.last_state == 5 && state != 5 && (len > 0 || total > 0) {
            lines.push(format!(
                "[helpkill] R{round} 结束 state={state} pool={total} selfRem={rem} selfAgain={again} kills={len}"
            ));
        }
        p.last_state = state;
    }
    for line in lines {
        crate::log_line(app, &line);
    }
}

/// **服务端这一拍出怪批次的权威行**：服务端 `AutoChessBattleSceneStatus.roundEnemies@0x30`
/// （`List<AutoChessBattleRoundEnemyInfo>`：enemyType@0x10 / enemyKey@0x18 / actionIndex@0x20 /
/// count@0x24 / round@0x28）。
///
/// 用途：校验 LoadingReadyUp 整局表属于本局，并直接覆盖当前回合（ADR-0208 / 0209）。
///
/// **按行自己的 `round` 分桶，不按 `status.round` 归**（ADR-0090）：这一份是「这一拍准备出哪一批」，
/// 客户端换回合前会先把下一回合的行填进来 —— 2026-12-05 R14 实测：`status.round` 还是 14，
/// 批次已经是 R15 的 `深池侦察犬×30 / 假想敌：丛生×6`，两拍之后 0.5 s 回合号才翻。
#[cfg(target_os = "windows")]
fn read_status_round_enemies(h: w::Handle, va: usize) -> BTreeMap<u32, Vec<LiveRound>> {
    let mut out: BTreeMap<u32, Vec<LiveRound>> = BTreeMap::new();
    let lp = w::rd_u64(h, va + 0x30).unwrap_or(0);
    for it in list_items(h, lp, 256) {
        let it = it as usize;
        let kind = w::rd_i32(h, it + 0x10).unwrap_or(-1);
        let Some(key) = read_str(h, w::rd_u64(h, it + 0x18).unwrap_or(0)) else {
            continue;
        };
        if !is_enemy_key(&key) {
            continue;
        }
        let action = w::rd_i32(h, it + 0x20).unwrap_or(0);
        let count = w::rd_i32(h, it + 0x24).unwrap_or(0);
        let round = w::rd_i32(h, it + 0x28).unwrap_or(0);
        if !(1..=15).contains(&round) || !(0..=50).contains(&count) {
            continue;
        }
        out.entry(round as u32).or_default().push(LiveRound {
            key,
            count,
            action,
            kind,
        });
    }
    out
}

/// 这一拍里**属于当前回合**的权威行（`status.roundEnemies` 按行自己的 `round` 分好桶之后）。
///
/// `cur_round` 不在 1..=15（还没读到状态 / 已结算）→ 空：不拿别的回合的行凑。
/// 批次里只剩别的回合的行时也返回空，调用方退回链上 `SceneRoundEnemyData` / 累计那份
/// （ADR-0090 §3）。
#[cfg(any(target_os = "windows", test))]
fn auth_rows_of_round(
    status_rounds: &BTreeMap<u32, Vec<LiveRound>>,
    cur_round: i32,
) -> Vec<LiveRound> {
    if !(1..=15).contains(&cur_round) {
        return Vec::new();
    }
    status_rounds
        .get(&(cur_round as u32))
        .cloned()
        .unwrap_or_default()
}

/// 【诊断】这份批次里出现了**别的回合**的行（客户端换回合前会预填下一回合）—— 内容一变只写一行，
/// 看到它就说明「整批按当前回合归」会错到哪去（ADR-0090）。
#[cfg(target_os = "windows")]
fn log_foreign_status_rounds(
    app: &tauri::AppHandle,
    cur_round: i32,
    status_rounds: &BTreeMap<u32, Vec<LiveRound>>,
) {
    let foreign: Vec<String> = status_rounds
        .keys()
        .filter(|r| **r != cur_round as u32)
        .map(|r| format!("R{r}"))
        .collect();
    if foreign.is_empty() {
        return;
    }
    // 轮询每 500 ms 一拍：只有「当前回合 / 别的回合」这组值变了才写，避免刷屏。
    let key = format!("{cur_round}|{}", foreign.join(","));
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for b in key.bytes() {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    static LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(u64::MAX);
    if LAST.swap(hash, Ordering::SeqCst) == hash {
        return;
    }
    crate::log_line(
        app,
        &format!(
            "排期：服务端批次里混着 {}（当前回合 R{cur_round}）—— 只收 R{cur_round} 自己的行，别的回合不碰（ADR-0090）",
            foreign.join(" / ")
        ),
    );
}

/// 这一回合的**主类型**（`enemyType` 下标）：按累计只数投票，`SPECIAL` 不参与
/// （ADR-0056 §5：特异会串场到别的回合；整回合只有 SPECIAL 时才认它是特异）。
///
/// 平票取小的 `kind` —— 和前端 `roundTypeOf` 同一条口径，同一份输入永远给同一个结果。
#[cfg(target_os = "windows")]
pub(crate) fn dominant_round_kind(rows: &[LiveRound]) -> Option<i32> {
    let mut tally: BTreeMap<i32, i32> = BTreeMap::new();
    for r in rows {
        if !(0..=50).contains(&r.count) || !is_enemy_key(&r.key) {
            continue;
        }
        *tally.entry(r.kind).or_insert(0) += r.count.max(0);
    }
    if tally.is_empty() {
        return None;
    }
    let mut pool: Vec<(i32, i32)> = tally
        .iter()
        .filter(|(k, _)| **k != SPECIAL_KIND)
        .map(|(k, v)| (*k, *v))
        .collect();
    if pool.is_empty() {
        pool = tally.into_iter().collect();
    }
    pool.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    pool.first().map(|p| p.0)
}

/// 把两批行并成一批：**按 `(action, key, kind)` 取并集，只数取大**（不删任何一行）。
///
/// `kind` 给了就只收这一类的行 —— 一回合就是一类特训，别的类混进来只可能是串场 / 另一张表的
/// 残留（`baseForceLevel` 那类非敌人键在 `is_enemy_key` 也一起挡掉了）。
#[cfg(target_os = "windows")]
pub(crate) fn union_round_rows(
    prev: &[LiveRound],
    next: &[LiveRound],
    kind: Option<i32>,
) -> Vec<LiveRound> {
    let mut map: BTreeMap<(i32, String, i32), i32> = BTreeMap::new();
    for r in prev.iter().chain(next.iter()) {
        if let Some(k) = kind {
            if r.kind != k {
                continue;
            }
        }
        if !(0..=50).contains(&r.count) || !is_enemy_key(&r.key) {
            continue;
        }
        let slot = map.entry((r.action, r.key.clone(), r.kind)).or_insert(0);
        *slot = (*slot).max(r.count);
    }
    map.into_iter()
        .map(|((action, key, kind), count)| LiveRound {
            key,
            count,
            action,
            kind,
        })
        .collect()
}

/// **临时诊断**：把链上 4 个 `RunTimeScenePlayerData` 的原始字打出来 ——
/// dump 与当前客户端可能不同版本，字段偏移要以实机为准（ADR-0054 的 players 靠它校准）。
#[cfg(target_os = "windows")]
pub fn dump_rt_players() -> String {
    use std::fmt::Write as _;
    let Some(pid) = w::find_pid(GAME_EXE) else {
        return "没找到 Arknights.exe".into();
    };
    let Some(proc) = w::open(pid) else {
        return "打不开进程（要提权）".into();
    };
    let h = proc.handle;
    let Some(cache) = cache_get() else {
        return "还没有缓存（先点「启动」扫一次）".into();
    };
    let Some(sd) = cache.sd else {
        return "缓存里没有 AutoChessBattleSceneData".into();
    };
    let Some(data) = module_data(h, sd, 0x30) else {
        return "sd+0x30 的 module 没有 data".into();
    };
    let dict = w::rd_u64(h, data + 0x10).unwrap_or(0) as usize;
    if dict == 0 {
        return "玩家字典为空".into();
    }
    let mut out = String::new();
    let _ = writeln!(out, "sd=0x{sd:X} data=0x{data:X} dict=0x{dict:X}");
    for (k, va) in dict_pairs(h, dict, 8) {
        let _ = writeln!(out, "\n== 玩家 key={k} @0x{va:X}");
        for off in (0x10..=0x50usize).step_by(4) {
            let v = w::rd_i32(h, va as usize + off).unwrap_or(-999);
            let _ = write!(out, "  +{off:#04x}: {v:<12}");
            if off % 16 == 12 {
                let _ = writeln!(out);
            }
        }
        let _ = writeln!(out);
    }
    out
}

// ---------------------------------------------------------------------------
// 盟约层数探针（ADR-0047 §3.3）：服务端那份每人 `bonds`
// ---------------------------------------------------------------------------

/// 一条服务端盟约（`AutoChessBattleChessBondInfo`）。**`stack` 才是层数**，客户端的
/// `GarrisonBond` 只有人数（见 `RecBond`）。
///
/// 五个槽（2026-12-02 用一局实机日志逐条对过）：
///
/// | 偏移 | 字段 | 实义 |
/// |---|---|---|
/// | `0x10` | `bondIdentifier` | 盟约 id（1..=26） |
/// | `0x14` | `stackCnt` | **持久层数**（0..999，只增不减） |
/// | `0x18` | `stackTmpCnt` | 本场临时层（备战期 0，战斗里才涨） |
/// | `0x1C` | `charCnt` | **在场人数**（和客户端那份 `GarrisonBond.stackCnt` 对得上） |
/// | `0x20` | `isActive` | 服务端激活（0/1） |
///
/// ⚠️ 以前少了 `stackTmpCnt` 这一格：把 `0x18` 当人数、`0x1C` 当激活，于是「人数」恒为 0、
/// 「激活」恒为 1；只要某个盟约人数涨到 2，`active ∈ {0,1}` 的校验就失败 → 整张表认不出来
/// （实机 R7 起全部 `读不到 bonds` 就是这个原因）。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrepBondEntry {
    /// `bondIdentifier`（整数；与 `autochess_bonds.json` 的 `identifier` 同一套）
    pub id: i32,
    /// `stackCnt` —— 持久层数
    pub stack: i32,
    /// `stackTmpCnt` —— 本场临时层（备战期 0）
    pub tmp: i32,
    /// `charCnt` —— 在场人数
    pub chars: i32,
    /// 服务端 `isActive`
    pub active: bool,
}

/// 一位玩家在某一回合的捕获：**首拍**（这一回合第一次读到）与**末拍**（离开这一回合前最后
/// 一次读到）。两拍都留着，是为了看「结算那一刻」到底落在哪一边。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrepBondRow {
    pub round: i32,
    pub uid: i32,
    /// 命中的槽位偏移（`AutoChessBattlePreparationStatus` 上 `0x28..=0x58` 里认出来的那个）
    pub slot: u32,
    pub first: Vec<PrepBondEntry>,
    pub last: Vec<PrepBondEntry>,
}

/// `prep_bonds_probe` 的返回：扫了多少拍 / 命中几次 / 最近一拍的状态 + 每个 (回合, 玩家) 的首末拍。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrepBondProbe {
    pub ticks: u32,
    pub hits: u32,
    /// 最近一拍的样子（`entries=4 state=3 round=7`）—— 没数据时看它就知道卡在哪一层
    pub why: String,
    pub rows: Vec<PrepBondRow>,
}

/// 探针的累积器（整局留着；换局按场景地址清空）。
#[cfg(target_os = "windows")]
#[derive(Default)]
struct PrepBondLog {
    /// 这一局的场景地址（换局就清）
    key: u64,
    ticks: u32,
    hits: u32,
    why: String,
    /// (回合, 玩家) → (槽位, 首拍, 末拍)
    rows: std::collections::BTreeMap<(i32, i32), (u32, Vec<PrepBondEntry>, Vec<PrepBondEntry>)>,
    /// 已经往 app.log 写过「首拍」/「末拍」的 (回合, 玩家) —— 日志只写一遍，不刷屏
    logged_first: std::collections::BTreeSet<(i32, i32)>,
    logged_last: std::collections::BTreeSet<(i32, i32)>,
    /// 这一局见过的最大回合（回合往前走就把上一回合的末拍刷出去）
    max_round: i32,
    /// 认不出 `bonds` 表时的现场只写一次（含每个槽的 size，够定位偏移）
    surveyed: bool,
    /// 正在看的回合 / 这一回合已经看了几拍（判「这个回合一直读不到」）
    round_seen: i32,
    round_ticks: u32,
    /// 已经诊断过「读不到 bonds」的回合（每回合只写一行）
    diagnosed: std::collections::BTreeSet<i32>,
    /// 这一回合连了几拍「表在、但整张全 0」（判「状态对象挑错了，要重扫」）
    zero_ticks: u32,
    zero_round: i32,
    /// 已经为重扫求过一次的回合（每回合最多一次，别把轮询拖死）
    rescan_asked: std::collections::BTreeSet<i32>,
}

/// 把一条 prep 条目的 `+0x28..=0x58` 每张表的 size 与首元素前 5 个 int 摊成一行。
///
/// 认不出 `bonds` / 某个回合一直读不到时用它定位：`+0x48=n26 [7,12,0,3,1]` 这种一眼就能
/// 对上「26 条、首条 bondIdentifier=7 / 层数 12 / 临时 0 / 人数 3 / 激活」。
#[cfg(target_os = "windows")]
fn prep_slot_survey(h: w::Handle, prep: usize) -> String {
    let mut slots = Vec::new();
    for off in (0x28..=0x58usize).step_by(8) {
        let lp = w::rd_u64(h, prep + off).unwrap_or(0);
        let n = list_size(h, lp).unwrap_or(-1);
        let head = list_items(h, lp, 1).first().map(|it| {
            let it = *it as usize;
            (0..5).map(|i| w::rd_i32(h, it + 0x10 + i * 4).unwrap_or(-9)).collect::<Vec<_>>()
        });
        slots.push(match head {
            Some(f) => format!("+{off:#04x}=n{n} {f:?}"),
            None => format!("+{off:#04x}=n{n}"),
        });
    }
    slots.join("; ")
}

/// 日志前缀：`app.log` 里 grep 它就够（`%APPDATA%\com.arknights.strongholdhud\app.log`）
const PREP_BONDS_TAG: &str = "[prep-bonds]";

/// 一条捕获压成一行：`10:12/3/1` = `bondIdentifier:层数/人数/激活`；临时层非 0 时写成
/// `10:12+2/3/1`（`+2` = 本场临时层，备战期一般没有）。
///
/// 只写「有层或有人」的那些槽 —— 服务端给的是整张 26 条的表，其余全是 0。
#[cfg(target_os = "windows")]
fn prep_bonds_line(rows: &[PrepBondEntry]) -> String {
    let parts: Vec<String> = rows
        .iter()
        .filter(|e| e.stack > 0 || e.chars > 0)
        .map(|e| {
            let stack = if e.tmp != 0 {
                format!("{}+{}", e.stack, e.tmp)
            } else {
                e.stack.to_string()
            };
            format!("{}:{}/{}/{}", e.id, stack, e.chars, e.active as i32)
        })
        .collect();
    if parts.is_empty() {
        "-".into()
    } else {
        parts.join(" ")
    }
}

#[cfg(target_os = "windows")]
static PREP_BONDS: OnceLock<Mutex<PrepBondLog>> = OnceLock::new();

/// 从一条 `AutoChessBattlePreparationStatus` 上认出 `bonds` 那张表。
///
/// 偏移不写死：dump 说 `charChess / equipChess / trapChess / positions / bonds` 五张表排在
/// `+0x28..=+0x48`，但这一段漂过（`effectEnemies` 就从 0x60 挪过），所以按形状认 ——
/// 条数 20..=26（服务端每回合给整张表）、每条五个槽
/// `bondIdentifier@0x10 / stackCnt@0x14 / stackTmpCnt@0x18 / charCnt@0x1C / isActive@0x20`
/// 全自洽，且 id 不重复。
#[cfg(target_os = "windows")]
fn prep_bonds_of_entry(h: w::Handle, prep: usize) -> Option<(usize, Vec<PrepBondEntry>)> {
    for off in (0x28..=0x58usize).step_by(8) {
        let lp = w::rd_u64(h, prep + off).unwrap_or(0);
        let Some(n) = list_size(h, lp) else { continue };
        if !(20..=26).contains(&n) {
            continue;
        }
        let items = list_items(h, lp, n as usize);
        if items.len() != n as usize {
            continue;
        }
        let mut rows = Vec::with_capacity(items.len());
        let mut ids = std::collections::BTreeSet::new();
        let mut ok = true;
        for it in items {
            let it = it as usize;
            // `bondIdentifier@0x10 stackCnt@0x14 stackTmpCnt@0x18 charCnt@0x1C isActive@0x20`
            let id = w::rd_i32(h, it + 0x10).unwrap_or(-1);
            let stack = w::rd_i32(h, it + 0x14).unwrap_or(-1);
            let tmp = w::rd_i32(h, it + 0x18).unwrap_or(-1);
            let chars = w::rd_i32(h, it + 0x1C).unwrap_or(-1);
            let active = w::rd_i32(h, it + 0x20).unwrap_or(-1);
            if !(1..=40).contains(&id)
                || !(0..=999).contains(&stack)
                || !(0..=999).contains(&tmp)
                || !(0..=20).contains(&chars)
                || !(0..=1).contains(&active)
                || !ids.insert(id)
            {
                ok = false;
                break;
            }
            rows.push(PrepBondEntry { id, stack, tmp, chars, active: active != 0 });
        }
        if ok && !rows.is_empty() {
            return Some((off, rows));
        }
    }
    None
}

/// 状态对象上「盟约载荷」有多厚：prep 条目 `bonds` 表里 `stackCnt + charCnt` 的总和。
///
/// 只给「别的判据全部打平」的候选做最后一道区分用。堆里同一个 `AutoChessBattleSceneStatus`
/// 会有多份（服务端网络那份 / 客户端镜像 / 模板），`state / round / forceEndTs` 一模一样，
/// **只有带真实载荷的那份有层数**。老判据打平时取到哪份由 HashMap 遍历顺序决定 ——
/// 于是出现过「R1~R7 整张表全 0、R8 又突然有数」（2026-12-03 19:05 那局）。
#[cfg(target_os = "windows")]
fn status_bond_richness(h: w::Handle, va: usize) -> u32 {
    let mut sum = 0u32;
    for (_uid, prep) in prep_entries_of_status(h, va) {
        let Some((_off, rows)) = prep_bonds_of_entry(h, prep) else { continue };
        for e in rows {
            if e.stack > 0 {
                sum = sum.saturating_add(e.stack as u32);
            }
            if e.chars > 0 {
                sum = sum.saturating_add(1);
            }
        }
    }
    sum
}

/// 把一个对象 `0x10..=0x60` 的指针槽摊成一行：每个槽的类名 + 表长 + 前两条的前 4 个 int。
///
/// 找「每人漏了几只」这类字段时用它 —— `AutoChessBattleStatusDataModel` 里 `selfBattleStatus`
/// 这一版是空的，但同族还有 `helpBattleStatus` / 每个玩家的 round status，先看形状再定位。
#[cfg(target_os = "windows")]
fn slots_line(h: w::Handle, obj: usize) -> String {
    slots_line_of(h, obj, 0x10, 0x60)
}

/// `slots_line` 的通用版：槽区间自己给（探针要看对象更大的那一截时用）。
///
/// 每个槽印「类名 + 表长」，表里前 3 条再印前 4 个 int；元素身上挂着 id 字符串的
/// （`AutoChessBattleEscapedEnemyInfo.enemyId` 这种）顺手印成 `#enemy_xxx` ——
/// 找「每人漏了谁」时，只看 int 是认不出敌人 id 的。
#[cfg(target_os = "windows")]
fn slots_line_of(h: w::Handle, obj: usize, from: usize, to: usize) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    for off in (from..=to).step_by(8) {
        let v = w::rd_u64(h, obj + off).unwrap_or(0) as usize;
        if v == 0 {
            continue;
        }
        let cls = w::rd_u64(h, v).and_then(|k| w::class_name(h, k)).unwrap_or_else(|| "?".into());
        let n = list_size(h, v as u64).unwrap_or(-1);
        let _ = write!(out, "+{off:#04x}={cls}/n{n} ");
        if (1..=32).contains(&n) {
            for it in list_items(h, v as u64, 3) {
                let it = it as usize;
                let ints: Vec<i32> = (0..4).map(|i| w::rd_i32(h, it + 0x10 + i * 4).unwrap_or(-9)).collect();
                let _ = write!(out, "{ints:?}");
                if let Some(s) = elem_string(h, it) {
                    let _ = write!(out, "#{s}");
                }
                let _ = write!(out, " ");
            }
            // 元素自己还可能挂着下一层（`{玩家: 漏怪表}` 这种）：头一条再摊一层槽的类名，
            // 不然「表里有表」在日志里只看得见一串 int。
            if let Some(first) = list_items(h, v as u64, 1).first().map(|x| *x as usize) {
                let mut deep = String::new();
                for off in (0x10..=0x40usize).step_by(8) {
                    let p = w::rd_u64(h, first + off).unwrap_or(0) as usize;
                    if p == 0 {
                        continue;
                    }
                    let c = w::rd_u64(h, p).and_then(|k| w::class_name(h, k)).unwrap_or_else(|| "?".into());
                    let _ = write!(deep, "+{off:#04x}={c}/n{} ", list_size(h, p as u64).unwrap_or(-1));
                }
                if !deep.is_empty() {
                    let _ = write!(out, "[1st {deep}]");
                }
            }
        }
    }
    out
}

/// 列表元素身上的 id 字符串（`enemy_*` / `char_*` / `aceffect_*`）：0x10 / 0x18 / 0x20 逐个试。
#[cfg(target_os = "windows")]
fn elem_string(h: w::Handle, it: usize) -> Option<String> {
    for off in [0x10usize, 0x18, 0x20] {
        if let Some(s) = read_str(h, w::rd_u64(h, it + off).unwrap_or(0)) {
            if plausible_id(&s) {
                return Some(s);
            }
        }
    }
    None
}

/// 每回合摊一次「盟约那两条链的裸字」——找真层数用（用户 2026-11-30：「stackCnt 绝对不是层数」）。
///
/// 打两行：
/// - `cli`：客户端 `RunTimeScenePlayerData.playerBattleData` 的每个指针槽（类名 + 表长），以及
///   `bonds` 表里每条的前 6 个 int；
/// - `srv`：服务端 prep 条目 `+0x48` 那张表里每条的前 8 个 int。
///
/// 层数在游戏里会变（战斗 / 进休整 / 休整结束），所以每回合抽一次按回合落在日志里，
/// 拿两回合的数字一比就能认出哪一格是层数。
#[cfg(target_os = "windows")]
fn dump_bonds_raw(app: &tauri::AppHandle, h: w::Handle, c: &Cache, st: Option<&LiveStatus>, round: i32) {
    use std::fmt::Write as _;
    use std::sync::atomic::{AtomicI32, Ordering};
    static LAST: AtomicI32 = AtomicI32::new(-1);
    if round <= 0 || LAST.swap(round, Ordering::Relaxed) == round {
        return;
    }
    let mut out = String::new();
    // ---- 客户端那份 ----
    let pbd = c
        .runtime_dict
        .and_then(|d| dict_pairs(h, d, 8).into_iter().find(|(k, _)| *k == 1).map(|(_, v)| v))
        .and_then(|v| w::rd_u64(h, v as usize + 0x28))
        .map(|p| p as usize)
        .filter(|p| *p != 0)
        .or_else(|| {
            c.runtime_players
                .iter()
                .find(|(va, _)| w::rd_i32(h, *va + 0x10) == Some(1))
                .and_then(|(va, _)| w::rd_u64(h, *va + 0x28))
                .map(|p| p as usize)
                .filter(|p| *p != 0)
        });
    if let Some(p) = pbd {
        let mut slots = Vec::new();
        for off in (0x10..=0x40usize).step_by(8) {
            let lp = w::rd_u64(h, p + off).unwrap_or(0);
            let name = w::rd_u64(h, lp as usize)
                .and_then(|k| w::class_name(h, k))
                .unwrap_or_else(|| "?".into());
            slots.push(format!("+{off:#04x}={name}/n{}", list_size(h, lp).unwrap_or(-1)));
        }
        let _ = writeln!(out, "cli pbd=0x{p:X} {}", slots.join(" "));
        for it in list_items(h, w::rd_u64(h, p + 0x30).unwrap_or(0), 40) {
            let it = it as usize;
            let id = read_str(h, w::rd_u64(h, it + 0x10).unwrap_or(0)).unwrap_or_default();
            let ints: Vec<i32> = (0..6).map(|i| w::rd_i32(h, it + 0x18 + i * 4).unwrap_or(-9)).collect();
            let _ = write!(out, "{id}:{ints:?} ");
        }
    } else {
        let _ = write!(out, "cli pbd=（没读到） ");
    }
    // ---- 服务端那份 ----
    if let Some(a) = c.status_addr {
        if let Some((uid, prep)) = prep_entries_of_status(h, a).into_iter().find(|(u, _)| *u == 1) {
            let lp = w::rd_u64(h, prep + 0x48).unwrap_or(0);
            let _ = write!(out, "\nsrv P{uid} n={} ", list_size(h, lp).unwrap_or(-1));
            for it in list_items(h, lp, 40) {
                let it = it as usize;
                let ints: Vec<i32> = (0..8).map(|i| w::rd_i32(h, it + 0x10 + i * 4).unwrap_or(-9)).collect();
                let _ = write!(out, "{ints:?} ");
            }
        }
    }
    // ---- 客户端战斗状态模型（找「每人漏了几只」的另一条路）----
    if let Some(center) = c.center_addr {
        if let Some(model) = battle_status_model(h, center) {
            let _ = write!(out, "\nbsm 0x{model:X} {}", slots_line(h, model));
            // `+0x18` 是 SelfBattleRoundStatus（本人那份）：把它的 int 摊出来，对 `enemyEscapedCnt`
            // 到底在哪个偏移（dump 说 0x34，但这一版自战三个数一直是 0，偏移可能漂了）
            let selfst = w::rd_u64(h, model + 0x18).unwrap_or(0) as usize;
            if selfst != 0 {
                let ints: Vec<i32> = (0..10).map(|i| w::rd_i32(h, selfst + 0x10 + i * 4).unwrap_or(-9)).collect();
                let _ = write!(out, "\nselfst {ints:?}");
            }
            // `+0x20` 是 Dictionary`2：**很可能就是「玩家 → 各人的 round status」**，
            // 有它就是每人漏几只的正解（不依赖联防有没有发生）
            let dict = w::rd_u64(h, model + 0x20).unwrap_or(0) as usize;
            if dict != 0 {
                let mut parts = Vec::new();
                for (k, v) in dict_pairs(h, dict, 8) {
                    let v = v as usize;
                    let cls = w::rd_u64(h, v).and_then(|x| w::class_name(h, x)).unwrap_or_else(|| "?".into());
                    let ints: Vec<i32> = (0..6).map(|i| w::rd_i32(h, v + 0x10 + i * 4).unwrap_or(-9)).collect();
                    parts.push(format!("{k}->{cls}{ints:?}"));
                }
                let _ = write!(out, "\ndict{{+0x20}}={}", parts.join(" "));
            }
        }
    }
    // ---- 漏怪候选（找真来源用）----
    if let Some(s) = st {
        let _ = write!(out, "\nleak self={}/{}/{} help={}", s.self_total, s.self_killed, s.self_escaped, s.escaped);
        if let Some(a) = c.status_addr {
            let lp = w::rd_u64(h, a + 0x68).unwrap_or(0);
            let mut costs = Vec::new();
            for it in list_items(h, lp, 8) {
                let it = it as usize;
                let uid = w::rd_i32(h, it + 0x10).unwrap_or(0);
                let cost = w::rd_i32(h, it + 0x14).unwrap_or(0);
                costs.push(format!("{uid}:{cost}"));
            }
            let _ = write!(out, " hpCost={}", costs.join(","));
        }
    }
    crate::log_line(app, &format!("{PREP_BONDS_TAG} 裸字 R{round} {out}"));
}

/// `SelfBattleData` 里那两张 `ListDict`2`（`+0x10` / `+0x50`，各 4 条 = 4 位玩家）逐条摊开。
///
/// 为什么盯这一处：一局实机（2026-11-30 17:41）里它是**唯一一处「每回合、每人一个数」**
/// 的东西 —— `help +0x18` 只记联防漏怪（没进联防的回合是 0 条），`settle +0x18` 只在
/// 首领结算时长出来（两条 `boss_3` / `boss_14`），而这两张表从 R2 起就一直是 4 条：
///
/// ```text
/// R2 +0x10 … [-9,-9,-9,-9] [-734634336, 2, 7, 1] [-9,-9,-9,-9]
/// R3 +0x10 … [-9,-9,-9,-9] [312399504, 3, 8, 3]  …
/// R5 +0x10 … [-9,-9,-9,-9] [439191792, 3, 20, 5]  …   +0x50 [0, 5, 8, 0]
/// ```
///
/// 元素到底是 `{hash, key, value, next}`（`Dictionary` 条目的排布）还是
/// `{key, ?, value, ?}`，要看同一回合「谁漏了几只」来对；所以每 (回合, 阶段) 摊一次、
/// 内容变了补一次，把 6 个 int 全打出来（只打 4 个会把 `next` 之外的那格切掉）。
#[cfg(target_os = "windows")]
fn dump_self_dict(app: &tauri::AppHandle, h: w::Handle, c: &Cache, st: Option<&LiveStatus>, round: i32) {
    use std::fmt::Write as _;
    use std::sync::Mutex;
    static LAST: Mutex<Option<(i32, String)>> = Mutex::new(None);
    let Some(sd) = c.sd else { return };
    let Some(d) = module_data(h, sd, 0x48) else { return };
    let mut out = String::new();
    for off in [0x10usize, 0x50] {
        let lp = w::rd_u64(h, d + off).unwrap_or(0);
        let n = list_size(h, lp).unwrap_or(-1);
        let items = w::rd_u64(h, (lp + 0x10) as usize).unwrap_or(0) as usize;
        let _ = write!(out, " +{off:#04x} n={n}");
        if !(0..=8).contains(&n) || items == 0 {
            continue;
        }
        // **别当成对象指针**：`#0/#2` 读成 -9、`#1/#3` 却能读出数，说明这是值类型表
        // （`List<KeyValuePair<…>>` 那种），数据从 `items+0x20` 起**连续的 int**。
        // 线性读一遍最不容易想当然：n=4 时 16 个 int 就是这 4 条的全部。
        let ints: Vec<i32> = (0..(n as usize * 4).min(32))
            .map(|k| w::rd_i32(h, items + 0x20 + k * 4).unwrap_or(-9))
            .collect();
        let _ = write!(out, " raw{ints:?}");
    }
    let state = st.map(|s| s.state).unwrap_or(-1);
    // **诊断只做最便宜的那几读**（2026-12-01 20:0x 教训：这里原来每拍都跑两遍整表解析，
    // 轮询被拖到几十秒一拍、界面卡在 R3 不动）。现在只读「两张表的指针 + 长度」，
    // 再加第一条 value 的 `List`1` 头与**第一项元素的字段槽** —— 定 enemyId 偏移够用了。
    {
        let mut got = String::new();
        for off in [0x10usize, 0x50] {
            let lp = w::rd_u64(h, d + off).unwrap_or(0);
            let pairs = list_dict_pairs(h, lp, 8);
            let _ = write!(got, " +{off:#04x} 共{}条", pairs.len());
            let Some((uid, v)) = pairs.first().copied() else { continue };
            let v = v as usize;
            if !(0x1_0000..0x8000_0000_0000).contains(&v) || v & 7 != 0 {
                continue;
            }
            let cls = w::rd_u64(h, v)
                .and_then(|k| w::class_name(h, k))
                .unwrap_or_default();
            let n = w::rd_i32(h, v + 0x18).unwrap_or(-1);
            let _ = write!(got, " {off:#04x}#{uid}={cls} n={n}");
            for it in list_items(h, v as u64, 1) {
                let it = it as usize;
                let icls = w::rd_u64(h, it)
                    .and_then(|k| w::class_name(h, k))
                    .unwrap_or_default();
                let _ = write!(got, " 项={icls}");
                if icls == "SelfEnemyInfo" {
                    let _ = write!(got, "{}", self_enemy_info_slots_line(h, it));
                    let _ = write!(
                        got,
                        " inst@0x10={} action@0x14={}",
                        w::rd_i32(h, it + 0x10).unwrap_or(-1),
                        w::rd_i32(h, it + 0x14).unwrap_or(-1)
                    );
                }
            }
        }
        out.push_str(&got);
    }
    let body = format!("[selfdict] R{round} state={state}{out}");
    let mut g = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let changed = match g.as_ref() {
        Some((r, s)) => *r != round || s != &body,
        None => true,
    };
    if !changed {
        return;
    }
    *g = Some((round, body.clone()));
    crate::log_line(app, &body);
}

/// 「回合结算」这一族对象的裸字普查：**每回合 / 内容一变**就往 `app.log` 写一行 `[settle]`。
///
/// 为什么要它：`337 SelfBattleEnemyEscapeUp` / `369 HelpBattleEnemyEscapeUp` 都只是**上报事件**，
/// 没走联防、漏怪直接扣血的那些回合可能一条都没有 —— 于是「每人漏了几只」不能只靠抓包。
/// 这里把客户端 / 服务端两边碰得到回合结算的地方一起摊出来，用一轮实机就能看出哪一处有明细：
///
/// | 标签 | 路径 | 说明 |
/// |---|---|---|
/// | `settle` | `sd+0x60` → `AutoChessBattleSceneSettleData` | 客户端结算模块（回合结算的原始包） |
/// | `self` | `sd+0x48` → `SelfBattleData` | 本人这一战（自战漏怪的正主候选） |
/// | `help` | `sd+0x50` → `HelpBattleData` | 已确认：`escapedEnemyInfos@0x18` = 联防漏怪 |
/// | `boss` | `sd+0x58` → `BossBattleData` | 首领战那一份 |
/// | `status` | 服务端状态对象 `0x60..0x88` | `settleBattleResult` / `AutoChessBattleSettleInfo` |
///
/// 只写**变化**（同一回合、同一份内容不重复写），所以一局下来最多几十行；判读口径：
/// 谁的表在「回合结束那两秒」长出条目、条目里带不带 `#enemy_xxx` 与 `uidIndex`。
#[cfg(target_os = "windows")]
fn dump_settle_probe(app: &tauri::AppHandle, h: w::Handle, c: &Cache, round: i32) {
    use std::fmt::Write as _;
    use std::sync::Mutex;
    static LAST: Mutex<Option<(i32, String)>> = Mutex::new(None);
    // 回合 0 也摊：结算屏 / 退出对局后这些对象还会在（`round` 读成 0），
    // 那正是「整局每回合漏怪」最可能被缓存的地方。内容没变不重复写，所以不会刷屏。
    let mut out = String::new();
    if let Some(sd) = c.sd {
        // 模块普查先摊一遍（`module → data` 的类名）：万一 `settle` 那个偏移这一版是 0，
        // 靠这张表就能按类名把结算模块找出来，不用再赌一次偏移。
        let mut census = String::new();
        for off in (0x10..=0x68usize).step_by(8) {
            let m = w::rd_u64(h, sd + off).unwrap_or(0) as usize;
            if m == 0 {
                continue;
            }
            let mcls = w::rd_u64(h, m)
                .and_then(|k| w::class_name(h, k))
                .unwrap_or_else(|| "?".into());
            let d = w::rd_u64(h, m + 0x18).unwrap_or(0) as usize;
            let dcls = w::rd_u64(h, d)
                .and_then(|k| w::class_name(h, k))
                .unwrap_or_else(|| "?".into());
            let _ = write!(census, "+{off:#04x}={mcls}→{dcls} ");
        }
        let _ = write!(out, "\nmods {census}");
        for (off, label) in [
            (0x48usize, "self"),
            (0x50, "help"),
            (0x58, "boss"),
            (0x60, "settle"),
        ] {
            let m = w::rd_u64(h, sd + off).unwrap_or(0) as usize;
            if m == 0 {
                let _ = write!(out, "\n{label}=0");
                continue;
            }
            let mcls = w::rd_u64(h, m)
                .and_then(|k| w::class_name(h, k))
                .unwrap_or_else(|| "?".into());
            let d = w::rd_u64(h, m + 0x18).unwrap_or(0) as usize;
            let dcls = w::rd_u64(h, d)
                .and_then(|k| w::class_name(h, k))
                .unwrap_or_else(|| "?".into());
            let _ = write!(
                out,
                "\n{label} m=0x{m:X}({mcls}) d=0x{d:X}({dcls}) {}",
                if d == 0 { String::new() } else { slots_line_of(h, d, 0x10, 0x60) }
            );
        }
    } else {
        out.push_str("\nsd=（没读到）");
    }
    if let Some(a) = c.status_addr {
        let _ = write!(out, "\nstatus 0x{a:X} {}", slots_line_of(h, a, 0x60, 0x88));
        // 每位玩家的 prep 条目整条摊开：`AutoChessBattlePreparationRoundAnalytics`（每回合的
        // 统计块，我们只解过 `chessGained` / `coinCost`，尾巴一直没解）如果要挂，就挂在这上面。
        // 它是**服务端按人按回合**给的，正好是「每人漏了几只」该待的地方。
        for (uid, prep) in prep_entries_of_status(h, a) {
            if uid <= 0 {
                continue;
            }
            let _ = write!(out, "\nprep P{uid} 0x{prep:X} {}", slots_line_of(h, prep, 0x10, 0x88));
        }
    }
    let mut g = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let changed = match g.as_ref() {
        Some((r, s)) => *r != round || s != &out,
        None => true,
    };
    if !changed {
        return;
    }
    *g = Some((round, out.clone()));
    crate::log_line(app, &format!("[settle] R{round} {out}"));
}

/// 读一份「结算数据」的正文：`settleState` + `bossSettleRecords`。
///
/// `state_off` 因为两份的布局差一格：客户端 `SettleData` 是 `isInSettle@0x10 / settleState@0x14`，
/// 服务端 `AutoChessBattleSettleInfo` 直接把 `settleState` 放在 `@0x10`；两边的首领表都在 `+0x18`，
/// 元素都是 `bossId@0x10 / isDead@0x18 / isHiddenBoss@0x19`（2026-12-12 的 `[settle]` 摊字实测：
/// 两条的第 `+0x18` 个 int 是 `1` 和 `257`，低字节 `isDead=1`、第二字节 `isHiddenBoss=1`）。
#[cfg(target_os = "windows")]
fn read_settle_body(
    h: w::Handle,
    data: usize,
    state_off: usize,
) -> Option<(Option<i32>, Vec<RecSettleBoss>)> {
    if data < 0x10000 {
        return None;
    }
    // `settleState` 只有 0/1；别的一律当没读到（对象被回收 / 偏移漂了）
    let state = w::rd_i32(h, data + state_off).filter(|v| (0..=1).contains(v));
    let mut bosses: Vec<RecSettleBoss> = Vec::new();
    if let Some(lp) = w::rd_u64(h, data + 0x18) {
        if lp >= 0x10000 && list_size(h, lp).unwrap_or(0) > 0 {
            for it in list_items(h, lp, 8) {
                let it = it as usize;
                if it < 0x10000 {
                    continue;
                }
                let Some(flags) = w::rd_u64(h, it + 0x18) else {
                    continue;
                };
                let boss_id = w::rd_u64(h, it + 0x10)
                    .and_then(|p| read_str(h, p))
                    .unwrap_or_default();
                bosses.push(RecSettleBoss {
                    boss_id,
                    dead: (flags & 0xFF) != 0,
                    hidden: ((flags >> 8) & 0xFF) != 0,
                });
            }
        }
    }
    if state.is_none() && bosses.is_empty() {
        return None;
    }
    Some((state, bosses))
}

/// 结算那一拍把「这一局怎么结束的」读出来（ADR-0174）：客户端 `SettleData` 优先，服务端兜底。
///
/// 两份同构，谁先有值用谁 —— 2026-12-12 00:38 那局两份都在（`SettleData` 2 条、`status+0x70` 也有）。
#[cfg(target_os = "windows")]
fn read_settle_result(
    h: w::Handle,
    sd: Option<usize>,
    status: Option<usize>,
    round: i32,
) -> Option<RecSettle> {
    let mut state = None;
    let mut bosses: Vec<RecSettleBoss> = Vec::new();
    // 两份都没读出来 = 这一局没有结算结果（别拿「空表」去猜 `earlyFail`）
    let mut got = false;
    if let Some(sd) = sd {
        // 链：`AutoChessBattleSceneData +0x60`（`AutoChessBattleSceneSettleData`）→ `+0x18`（`SettleData`）
        let module = w::rd_u64(h, sd + 0x60).unwrap_or(0) as usize;
        let data = if module >= 0x10000 {
            w::rd_u64(h, module + 0x18).unwrap_or(0) as usize
        } else {
            0
        };
        if data >= 0x10000
            && w::class_name(h, w::rd_u64(h, data).unwrap_or(0)).as_deref() == Some("SettleData")
        {
            if let Some((s, b)) = read_settle_body(h, data, 0x14) {
                state = s;
                bosses = b;
                got = true;
            }
        }
    }
    if bosses.is_empty() {
        if let Some(a) = status {
            // 这一版 `settleBattleResult` 在 `+0x70`（`+0x78` 已经让给 `globalBattleEffects`，
            // 见 `docs/research/卫戍协议_战场状态对象AutoChessBattleSceneStatus.md` §1）
            let data = w::rd_u64(h, a + 0x70).unwrap_or(0) as usize;
            if data >= 0x10000
                && w::class_name(h, w::rd_u64(h, data).unwrap_or(0)).as_deref()
                    == Some("AutoChessBattleSettleInfo")
            {
                if let Some((s, b)) = read_settle_body(h, data, 0x10) {
                    if state.is_none() {
                        state = s;
                    }
                    bosses = b;
                    got = true;
                }
            }
        }
    }
    if !got {
        return None;
    }
    let kind = settle_kind(round, state, &bosses).to_string();
    Some(RecSettle {
        round,
        state,
        bosses,
        kind,
    })
}

/// 把「首领死活」翻成一句结论（ADR-0174）。
///
/// | `bossSettleRecords` | 结论 |
/// |---|---|
/// | 隐秘首领死了 | `hideWin`（R14 + R15 全通） |
/// | 有隐秘首领、没死 | `hideFail`（R14 过了，折在 R15） |
/// | 只有普通首领、死了 | `normWin`（R14 过了，没进隐秘核心） |
/// | 只有普通首领、没死 | `normFail`（折在 R14） |
/// | 没有首领记录、回合 ≤ 13 | `earlyFail`（R1~R13 阵亡） |
/// | 其它 | `unknown`（不画，别猜） |
fn settle_kind(round: i32, state: Option<i32>, bosses: &[RecSettleBoss]) -> &'static str {
    let hidden = bosses.iter().find(|b| b.hidden);
    let normal = bosses.iter().find(|b| !b.hidden);
    match (hidden, normal) {
        (Some(h), _) if h.dead => "hideWin",
        (Some(_), _) => "hideFail",
        (None, Some(n)) if n.dead => "normWin",
        (None, Some(_)) => "normFail",
        // 没有首领记录：只可能是提前阵亡。`settleState=SUCCESS` 又没有首领记录是怪数据，不当结论。
        (None, None) => {
            if (1..14).contains(&round) && state != Some(1) {
                "earlyFail"
            } else {
                "unknown"
            }
        }
    }
}

/// 结算相关类的类指针缓存（pid + 类名 → classes）。
///
/// 类指针在进程内不变；`class_from_name` 要扫整堆（2~3 s），放在结算那一刻做太慢。
/// `start` 时预热一次，结算只按类指针扫实例。
#[cfg(target_os = "windows")]
static TITLE_CLASSES: Mutex<Option<(u32, std::collections::BTreeMap<String, Vec<u64>>)>> =
    Mutex::new(None);

#[cfg(target_os = "windows")]
fn settle_title_classes(h: w::Handle, pid: u32, name: &str) -> Vec<u64> {
    {
        let g = TITLE_CLASSES.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((p, m)) = g.as_ref() {
            if *p == pid {
                if let Some(v) = m.get(name) {
                    return v.clone();
                }
            }
        }
    }
    let all = w::regions(h);
    let v = class_from_name(h, &all, name);
    {
        let mut g = TITLE_CLASSES.lock().unwrap_or_else(|e| e.into_inner());
        if g.as_ref().map(|(p, _)| *p) != Some(pid) {
            *g = Some((pid, Default::default()));
        }
        if let Some((_, m)) = g.as_mut() {
            m.insert(name.to_string(), v.clone());
        }
    }
    v
}

/// 预热结算称号的类指针（`start` 里起一条线程；不在结算那一刻扫）。
#[cfg(target_os = "windows")]
fn spawn_title_class_warmup() {
    std::thread::spawn(|| {
        let Some(pid) = w::find_pid(GAME_EXE) else { return };
        let Some(proc) = w::open(pid) else { return };
        for name in [
            "AutoChessSettleGameTeamViewModel",
            "AutoChessSeasonSettleTeamInfo",
            "AutoChessSettleGameTeamView",
            "AutoChessSettleGamePersonalViewModel",
        ] {
            let _ = settle_title_classes(proc.handle, pid, name);
        }
    });
}

/// 读结算名片上的称号（ADR-0192）。
///
/// 链：`AutoChessSettleGameTeamViewModel.playerCardList@0x38`（`List<...PlayerCardViewModel>`）
/// → 每张卡 `uid@0x10` / `position@0x1c` / `titleList@0x48`（`List<...PlayerTitleViewModel>`）
/// → 每枚称号 `picId@0x10`（`comment_icon_1_0`）。
///
/// 结算界面在 `state=7` 之后还会挂十几秒，而 `AutoChessSettleGameViewModel.LoadData` 一进结算
/// 就把 `playerCardList` 填满（不依赖切到「同盟」页），所以独立探针有几秒的窗口。
#[cfg(target_os = "windows")]
fn read_settle_titles(h: w::Handle, pid: u32) -> Option<Vec<RecTitle>> {
    let all = w::regions(h);
    let module = w::regions_module(h);
    // 类指针用预热缓存（`start` 里已经扫过一次）；缓存空才回退到整堆找
    let mut classes = settle_title_classes(h, pid, "AutoChessSettleGameTeamViewModel");
    if classes.is_empty() {
        classes = class_from_name(h, &all, "AutoChessSettleGameTeamViewModel");
    }
    if classes.is_empty() {
        classes = class_from_name_split(h, &module, &all, "AutoChessSettleGameTeamViewModel");
    }
    for cls in classes {
        for vm in instances_of_class(h, &all, cls, 4096) {
            let cards = list_items(h, w::rd_u64(h, vm + 0x38).unwrap_or(0), 8);
            if cards.is_empty() {
                continue;
            }
            let mut out: Vec<RecTitle> = Vec::new();
            for card in cards {
                let card = card as usize;
                let uid = w::rd_u64(h, card + 0x10)
                    .and_then(|s| read_str(h, s))
                    .unwrap_or_default();
                let owner = w::rd_i32(h, card + 0x1c).unwrap_or(0);
                for t in list_items(h, w::rd_u64(h, card + 0x48).unwrap_or(0), 32) {
                    let Some(pic) = w::rd_u64(h, t as usize + 0x10).and_then(|s| read_str(h, s))
                    else {
                        continue;
                    };
                    if pic.starts_with("comment_icon_") {
                        out.push(RecTitle {
                            owner,
                            uid: uid.clone(),
                            pic,
                        });
                    }
                }
            }
            if !out.is_empty() {
                return Some(out);
            }
        }
    }
    // UI 视图模型这条路没拿到（Lua 热修改写 / 名片还没建）→ 依次读结算响应的 teamInfo /
    // 个人视图模型 / 响应根对象
    read_settle_titles_from_team_info(h, pid)
        .or_else(|| read_settle_titles_from_team_view(h, pid))
        .or_else(|| read_settle_titles_from_personal(h, pid))
}

/// 结算称号的第三条路：`AutoChessSettleGameTeamView.m_playerCardList@0x118`
/// （同盟页的 MonoBehaviour；视图模型没建出来时它可能已经渲染过名片）。
#[cfg(target_os = "windows")]
fn read_settle_titles_from_team_view(h: w::Handle, pid: u32) -> Option<Vec<RecTitle>> {
    let all = w::regions(h);
    let classes = settle_title_classes(h, pid, "AutoChessSettleGameTeamView");
    let mut out: Vec<RecTitle> = Vec::new();
    let mut seen: std::collections::BTreeSet<(i32, String, String)> =
        std::collections::BTreeSet::new();
    for cls in classes {
        for view in instances_of_class(h, &all, cls, 4096) {
            for card in list_items(h, w::rd_u64(h, view + 0x118).unwrap_or(0), 8) {
                let card = card as usize;
                let uid = w::rd_u64(h, card + 0x10)
                    .and_then(|s| read_str(h, s))
                    .unwrap_or_default();
                let owner = w::rd_i32(h, card + 0x1c).unwrap_or(0);
                for t in list_items(h, w::rd_u64(h, card + 0x48).unwrap_or(0), 32) {
                    let Some(pic) = w::rd_u64(h, t as usize + 0x10).and_then(|s| read_str(h, s))
                    else {
                        continue;
                    };
                    if pic.starts_with("comment_icon_") && seen.insert((owner, uid.clone(), pic.clone())) {
                        out.push(RecTitle {
                            owner,
                            uid: uid.clone(),
                            pic,
                        });
                    }
                }
            }
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// 结算称号的第四条路：个人结算视图模型（`AutoChessSettleGamePersonalViewModel`）自带的
/// `m_selfTeamInfo@0xD0` —— 只覆盖自己，但「同盟」页没打开时它通常还在。
#[cfg(target_os = "windows")]
fn read_settle_titles_from_personal(h: w::Handle, pid: u32) -> Option<Vec<RecTitle>> {
    let all = w::regions(h);
    let classes = settle_title_classes(h, pid, "AutoChessSettleGamePersonalViewModel");
    for cls in classes {
        for pvm in instances_of_class(h, &all, cls, 4096) {
            let ti = w::rd_u64(h, pvm + 0xD0).unwrap_or(0) as usize;
            if ti < 0x10000 {
                continue;
            }
            let uid = w::rd_u64(h, ti + 0x10)
                .and_then(|s| read_str(h, s))
                .unwrap_or_default();
            let owner = w::rd_i32(h, ti + 0x18).unwrap_or(0);
            let card = w::rd_u64(h, ti + 0x28).unwrap_or(0) as usize;
            if card < 0x10000 {
                continue;
            }
            let mut out = Vec::new();
            for id in list_items(h, w::rd_u64(h, card + 0x10).unwrap_or(0), 32) {
                let Some(id) = read_str(h, id) else { continue };
                if id.starts_with("comment_") {
                    out.push(RecTitle {
                        owner,
                        uid: uid.clone(),
                        pic: id,
                    });
                }
            }
            if !out.is_empty() {
                return Some(out);
            }
        }
    }
    None
}

/// 结算称号读不到时的现场（ADR-0192）：类 / 实例 / 名片数。
///
/// 只在探针第一次失败时调一次，用来区分「对象没长出来」和「偏移变了」。
#[cfg(target_os = "windows")]
fn settle_title_stats(h: w::Handle, pid: u32) -> String {
    let all = w::regions(h);
    let classes = settle_title_classes(h, pid, "AutoChessSettleGameTeamViewModel");
    let mut insts = 0usize;
    let mut cards = 0usize;
    for cls in &classes {
        for vm in instances_of_class(h, &all, *cls, 4096) {
            insts += 1;
            cards += list_items(h, w::rd_u64(h, vm + 0x38).unwrap_or(0), 8).len();
        }
    }
    format!("类 {} / 实例 {insts} / 名片 {cards}", classes.len())
}

/// 结算称号的第二条路：`AutoChessSeasonSettleTeamInfo`（服务端结算响应的每人一条）。
///
/// Lua 热修改写 `AutoChessSettleGameViewModel.LoadData` 时，C# 名片可能不走原生加载；
/// 但 `AutoChessSeasonSettleTeamInfo` 是结算响应本身的对象，`card.titleList@0x10` 就是
/// `comment_*` id 列表。这条能绕开 UI 视图模型。
#[cfg(target_os = "windows")]
fn read_settle_titles_from_team_info(h: w::Handle, pid: u32) -> Option<Vec<RecTitle>> {
    let all = w::regions(h);
    let classes = settle_title_classes(h, pid, "AutoChessSeasonSettleTeamInfo");
    let mut out: Vec<RecTitle> = Vec::new();
    let mut seen: std::collections::BTreeSet<(i32, String)> = std::collections::BTreeSet::new();
    for cls in classes {
        for ti in instances_of_class(h, &all, cls, 4096) {
            let uid = w::rd_u64(h, ti + 0x10)
                .and_then(|s| read_str(h, s))
                .unwrap_or_default();
            let owner = w::rd_i32(h, ti + 0x18).unwrap_or(0);
            if uid.is_empty() || !seen.insert((owner, uid.clone())) {
                continue;
            }
            let card = w::rd_u64(h, ti + 0x28).unwrap_or(0) as usize;
            if card < 0x10000 {
                continue;
            }
            for id in list_items(h, w::rd_u64(h, card + 0x10).unwrap_or(0), 32) {
                let Some(id) = read_str(h, id) else { continue };
                if id.starts_with("comment_") {
                    out.push(RecTitle {
                        owner,
                        uid: uid.clone(),
                        pic: id,
                    });
                }
            }
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// 结算称号探针：结算落盘后起一条线程，等 `AutoChessSettleGameTeamViewModel` 长出来再补写 JSON。
///
/// 为什么不塞在 `poll` 里：`state=7` 只有 0.3 s（ADR-0174），而结算界面本身还挂着十几秒；
/// 扫描是几秒级的活，塞进 poll 会把落盘 / 收工一起拖住。探针独立跑，写完就退。
#[cfg(target_os = "windows")]
fn spawn_settle_titles_probe(app: tauri::AppHandle, path: String) {
    use std::sync::Mutex;
    static LAST: Mutex<Option<String>> = Mutex::new(None);
    {
        let mut g = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if g.as_deref() == Some(path.as_str()) {
            return;
        }
        *g = Some(path.clone());
    }
    std::thread::spawn(move || {
        crate::log_line(&app, "[titles] 结算已落盘，等结算名片（每次扫描约 2~3 s，最多 8 次）");
        let mut logged_stats = false;
        for _ in 0..8 {
            std::thread::sleep(Duration::from_millis(500));
            let Some(pid) = w::find_pid(GAME_EXE) else {
                return;
            };
            let Some(proc) = w::open(pid) else {
                continue;
            };
            let Some(titles) = read_settle_titles(proc.handle, pid) else {
                if !logged_stats {
                    logged_stats = true;
                    crate::log_line(
                        &app,
                        &format!("[titles] 第一次没读到：{}", settle_title_stats(proc.handle, pid)),
                    );
                }
                continue;
            };
            let name = path
                .rsplit(['\\', '/'])
                .next()
                .unwrap_or(path.as_str())
                .to_string();
            if patch_saved_titles(&path, &titles) {
                let players = titles
                    .iter()
                    .map(|t| t.owner)
                    .collect::<std::collections::BTreeSet<_>>();
                crate::log_line(
                    &app,
                    &format!(
                        "[titles] 结算称号 {} 条 / {} 位玩家（已补写进 {name}）",
                        titles.len(),
                        players.len()
                    ),
                );
            } else {
                crate::log_line(&app, &format!("[titles] 读到 {} 条，但没补进 {name}", titles.len()));
            }
            return;
        }
        crate::log_line(&app, "[titles] 结算界面里没读到称号（这一局不写 titles）");
    });
}

/// 把 `records.titles` **就地**写进已经落盘的那份 JSON（ADR-0192；gzip 存档见 ADR-0234）。
///
/// `write_match_plan` 落盘的那份一定会写 `"titles": []`（`Records` 这一格没有 skip），所以这里只替换
/// 方括号里的内容；`pic` 里没有 `]`，找第一个 `]` 就够。旧明文与新的 gzip 都走同一条文本补写，
/// gzip 那份解压 → 改文本 → 再压缩，其他字节保持不动。
#[cfg(target_os = "windows")]
fn patch_saved_titles(path: &str, titles: &[RecTitle]) -> bool {
    let Ok(raw) = std::fs::read(path) else {
        return false;
    };
    let compressed = crate::matchfile::is_gzip(&raw);
    let Ok(plain) = crate::matchfile::decode_json_bytes(&raw) else {
        return false;
    };
    let Ok(text) = String::from_utf8(plain) else {
        return false;
    };
    let Some(key) = text.find("\"titles\"") else {
        return false;
    };
    let after_key = key + "\"titles\"".len();
    let Some(colon) = text[after_key..].find(':') else {
        return false;
    };
    let mut start = after_key + colon + 1;
    while text.as_bytes().get(start) == Some(&b' ') {
        start += 1;
    }
    if text.as_bytes().get(start) != Some(&b'[') {
        return false;
    }
    let Some(close) = text[start..].find(']') else {
        return false;
    };
    let end = start + close + 1;
    let Ok(want) = serde_json::to_string(titles) else {
        return false;
    };
    if &text[start..end] == want {
        return true;
    }
    let mut out = String::with_capacity(text.len() + want.len());
    out.push_str(&text[..start]);
    out.push_str(&want);
    out.push_str(&text[end..]);
    let out_bytes = if compressed {
        match crate::matchfile::gzip_json_bytes(out.as_bytes()) {
            Ok(b) => b,
            Err(_) => return false,
        }
    } else {
        out.into_bytes()
    };
    let tmp = format!("{path}.titles.tmp");
    if std::fs::write(&tmp, out_bytes).is_err() {
        return false;
    }
    if std::fs::rename(&tmp, path).is_ok() {
        return true;
    }
    let _ = std::fs::remove_file(&tmp);
    false
}

/// 自战漏怪的「敌人 id 反查」诊断：**每回合只写一次**（内容没变不重复）。
///
/// 2026-12-01 实机 R7 的 14 只全是「（未识别）」：`337` 有 inst，应出映射却是空的 ——
/// 下一局靠这行看是「映射没读到」还是「映射里没这个 inst」。
#[cfg(target_os = "windows")]
fn log_self_map_diag(
    app: &tauri::AppHandle,
    h: w::Handle,
    b: &RecBook,
    round: i32,
    map: &BTreeMap<i32, String>,
    status: Option<usize>,
    sd: Option<usize>,
    bounty: Option<&LiveBounty>,
) {
    use std::sync::Mutex;
    static LOGGED: Mutex<Option<(i32, usize)>> = Mutex::new(None);
    if !(1..=15).contains(&round) {
        return;
    }
    let misses: Vec<i32> = b
        .self_escapes
        .get(&round)
        .map(|m| {
            m.values()
                .filter(|e| e.enemy.is_empty() && e.inst > 0)
                .map(|e| e.inst)
                .collect()
        })
        .unwrap_or_default();
    let mut g = LOGGED.lock().unwrap_or_else(|e| e.into_inner());
    let sig = (round, misses.len());
    if g.as_ref() == Some(&sig) {
        return;
    }
    *g = Some(sig);
    if misses.is_empty() {
        return;
    }
    let mut keys: Vec<i32> = map.keys().copied().take(8).collect();
    keys.sort();
    crate::log_line(
        app,
        &format!(
            "[leaks] R{round} 自战漏 {} 只没反查到敌人（应出映射 n={} 样本={keys:?} 缺的 inst 样本={:?}）",
            misses.len(),
            map.len(),
            misses.iter().take(8).collect::<Vec<_>>()
        ),
    );
    // 映射为空 = `selfBattleInfo` 没认出来。把状态对象 0x30~0x80 的槽摊一遍（类名 + 表长 +
    // 首元素前几个 int），下一局据此把偏移 / 类名改对 —— 2026-12-01 那局一直是 `n=0`，
    // 而 `bounty.players` 有值（说明状态对象在），所以问题就在 selfBattleInfo 这一格。
    if map.is_empty() {
        let (src, n, total) = bounty
            .map(|bo| (bo.src.as_str(), bo.enemies.len(), bo.total))
            .unwrap_or(("-", 0, 0));
        let survey = status
            .map(|va| slots_line_of(h, va, 0x30, 0x80))
            .unwrap_or_else(|| "status=（没读到）".into());
        // 链上那份 `SelfBattleData`（`sd+0x48`）也摊一遍：它的 `+0x10` 是 `ListDict`（每人的），
        // 真正的 enemyInfos 在哪一格还没定 —— 下一局按这行改 `bounty_enemies_of_chain`。
        let chain = sd
            .and_then(|sd| module_data(h, sd, 0x48))
            .map(|d| format!("chain d=0x{d:X} {}", slots_line_of(h, d, 0x10, 0x60)))
            .unwrap_or_else(|| "chain=（没读到）".into());
        crate::log_line(
            app,
            &format!("[bounty] R{round} selfBattleInfo 没认出来 src={src} enemies={n} total={total} {survey} | {chain}"),
        );
    }
}

/// 每一拍吃一次：把 4 位玩家 prep 条目里的 `bonds` 记下来（按回合留首拍 / 末拍），
/// 并**自己往 `app.log` 写一份**（用户 2026-11-29：「你需要的东西记录到日志里去，尽量别让我配合」）。
///
/// 日志口径（`grep [prep-bonds]` 就是全部）：
/// - `R7 P1 首 +40 …` —— 这一回合第一次读到（= 上一回合结算后的层数），每 (回合, 玩家) 一条；
/// - `R7 P1 末 +40 …` —— 离开这一回合前最后一拍；和首拍一样就标 `（同首）`；
/// - `没认出 bonds 表 … 槽：…` —— 偏移没认出来时把每张表的 size 与首元素摊一遍（一局只写一次）。
#[cfg(target_os = "windows")]
fn capture_prep_bonds(
    app: &tauri::AppHandle,
    h: w::Handle,
    status_va: usize,
    round: i32,
    state: i32,
    key: u64,
) -> bool {
    let entries = prep_entries_of_status(h, status_va);
    let mut lines: Vec<String> = Vec::new();
    let mut want_rescan = false;
    {
        let log = PREP_BONDS.get_or_init(|| Mutex::new(PrepBondLog::default()));
        let mut g = log.lock().unwrap_or_else(|e| e.into_inner());
        // **只在「回合倒退」时清空**（= 真换了一局，新局从 R1 起）：
        // · `key = 0` = 这一拍场景对象没了（R15 首领战 / 结算），**不能清** —— 一清这一局
        //   攒下的层数就全没了，而记录本那边是「沿用上一拍身份」的口径（`record_book`）；
        // · 地址变了也**不清**：同一局里场景对象会被重建（`record_book` 就是这么处理的），
        //   一清就会丢掉前面几回合的层数；只看回合号是否倒退来判换局。
        let round_back = (1..=15).contains(&round) && g.max_round > 0 && round < g.max_round;
        if round_back {
            g.rows.clear();
            g.logged_first.clear();
            g.logged_last.clear();
            g.ticks = 0;
            g.hits = 0;
            g.max_round = 0;
            g.surveyed = false;
            g.zero_ticks = 0;
            g.zero_round = 0;
            g.rescan_asked.clear();
        }
        if key != 0 {
            g.key = key;
        }
        g.ticks = g.ticks.saturating_add(1);
        g.why = format!("entries={} status=0x{status_va:X} state={state} round={round}", entries.len());
        if (1..=15).contains(&round) && round > g.max_round {
            g.max_round = round;
        }
        // 回合往前走 / 进结算 → 把这一回合之前的「末拍」刷出去（首末不一致才有信息量）
        let cut = if matches!(state, 7 | 8) { i32::MAX } else { round };
        let pending: Vec<((i32, i32), (u32, Vec<PrepBondEntry>, Vec<PrepBondEntry>))> = g
            .rows
            .iter()
            .filter(|(k, _)| k.0 < cut && !g.logged_last.contains(k))
            .map(|(k, v)| (*k, v.clone()))
            .collect();
        for ((r, uid), (slot, first, last)) in pending {
            let same = first == last;
            lines.push(format!(
                "{PREP_BONDS_TAG} R{r} P{uid} 末 +{slot:02x}{} {}",
                if same { "（同首）" } else { "" },
                prep_bonds_line(&last)
            ));
            g.logged_last.insert((r, uid));
        }

        let mut parsed = 0u32;
        let mut nonzero = false;
        if !entries.is_empty() && (1..=15).contains(&round) {
            for (uid, prep) in entries {
                if uid <= 0 {
                    continue;
                }
                let Some((off, rows)) = prep_bonds_of_entry(h, prep) else { continue };
                parsed += 1;
                if rows.iter().any(|e| e.stack > 0 || e.chars > 0) {
                    nonzero = true;
                }
                g.hits = g.hits.saturating_add(1);
                let slot = off as u32;
                let k = (round, uid);
                if !g.rows.contains_key(&k) {
                    g.rows.insert(k, (slot, rows.clone(), rows.clone()));
                    g.logged_first.insert(k);
                    lines.push(format!(
                        "{PREP_BONDS_TAG} R{round} P{uid} 首 +{slot:02x} {}",
                        prep_bonds_line(&rows)
                    ));
                } else if let Some(e) = g.rows.get_mut(&k) {
                    e.0 = slot;
                    e.2 = rows;
                }
            }
        }

        // 一局里摊一次「每张表的形状」：认出来了也摊（好确认认的是不是 `bonds` 那张），
        // 一条都没认出来时这一个就够我定位偏移
        if !g.surveyed && (g.hits > 0 || (g.ticks >= 20 && !g.rows.is_empty())) {
            if let Some((uid, prep)) = prep_entries_of_status(h, status_va).into_iter().find(|(u, _)| *u > 0) {
                lines.push(format!(
                    "{PREP_BONDS_TAG} 槽位普查 P{uid} {} 槽：{}",
                    g.why,
                    prep_slot_survey(h, prep)
                ));
                g.surveyed = true;
            }
        }

        // 某个回合迟迟读不到（换了回合还在用旧对象 / 表变了）：每回合诊断一行，别只给个空白
        if g.round_seen != round {
            g.round_seen = round;
            g.round_ticks = 0;
        }
        g.round_ticks = g.round_ticks.saturating_add(1);
        let has_row = g.rows.keys().any(|(r, _)| *r == round);
        if (1..=15).contains(&round)
            && !has_row
            && g.round_ticks >= 20
            && !g.diagnosed.contains(&round)
        {
            let tail = match prep_entries_of_status(h, status_va).into_iter().find(|(u, _)| *u > 0) {
                Some((uid, prep)) => format!("P{uid} 槽：{}", prep_slot_survey(h, prep)),
                None => "连 prep 条目都没读到".into(),
            };
            lines.push(format!("{PREP_BONDS_TAG} R{round} 读不到 bonds：{} {tail}", g.why));
            g.diagnosed.insert(round);
        }

        // ---- 「表在、但整张全 0」= 很可能挑到了同一状态的另一份副本 ----
        //
        // 判据：prep 条目认出来了（`parsed > 0`）、四位的表都解析得出来、但一条 `stackCnt`/`charCnt`
        // 都没有。这时求一次重扫（`Poll::Rescan`）：`scan` 里打平时的最后一条判据是
        // 「哪份带盟约载荷」，重扫能换到带数的那份。每回合最多求一次，且要连续几十拍才认，
        // 免得开局真的全 0 时把轮询拖在这上面。
        if g.zero_round != round {
            g.zero_round = round;
            g.zero_ticks = 0;
        }
        if parsed > 0 && !nonzero && (1..=15).contains(&round) {
            g.zero_ticks = g.zero_ticks.saturating_add(1);
        } else {
            g.zero_ticks = 0;
        }
        if g.zero_ticks >= 60
            && !g.rescan_asked.contains(&round)
            && matches!(state, 2..=6 | 100..=104)
        {
            g.rescan_asked.insert(round);
            want_rescan = true;
            // 记住「这一份先别用」（ADR-0138）：否则下一趟重扫还会从提示窗口把它捡回来
            reject_status(status_va, round);
            lines.push(format!(
                "{PREP_BONDS_TAG} R{round} 层数整张全 0（{}）→ 丢掉状态对象 0x{status_va:X} 重扫（这一趟强制全量）",
                g.why
            ));
        }
    }
    for l in lines {
        crate::log_line(app, &l);
    }
    want_rescan
}

/// 一局结束（落盘那一刻）把还没刷的「末拍」补上 —— R15 不会再有下一回合来触发 flush。
#[cfg(target_os = "windows")]
pub fn flush_prep_bonds(app: &tauri::AppHandle) {
    let mut lines: Vec<String> = Vec::new();
    if let Some(m) = PREP_BONDS.get() {
        let mut g = m.lock().unwrap_or_else(|e| e.into_inner());
        let pending: Vec<((i32, i32), (u32, Vec<PrepBondEntry>, Vec<PrepBondEntry>))> = g
            .rows
            .iter()
            .filter(|(k, _)| !g.logged_last.contains(k))
            .map(|(k, v)| (*k, v.clone()))
            .collect();
        for ((r, uid), (slot, first, last)) in pending {
            let same = first == last;
            lines.push(format!(
                "{PREP_BONDS_TAG} R{r} P{uid} 末 +{slot:02x}{} {}",
                if same { "（同首）" } else { "" },
                prep_bonds_line(&last)
            ));
            g.logged_last.insert((r, uid));
        }
        // 一局结束：下一局的 `key` 变了会清空，这里只把「已刷」记下来
    }
    for l in lines {
        crate::log_line(app, &l);
    }
}

#[cfg(not(target_os = "windows"))]
pub fn flush_prep_bonds(_app: &tauri::AppHandle) {}

/// 探针出口：把累积下来的捕获摊成结构化数据（前端用盟约表把 `id` 翻成名字）。
#[cfg(target_os = "windows")]
pub fn prep_bonds_probe() -> PrepBondProbe {
    let (ticks, hits, why, rows) = match PREP_BONDS.get() {
        Some(m) => {
            let g = m.lock().unwrap_or_else(|e| e.into_inner());
            (g.ticks, g.hits, g.why.clone(), g.rows.clone())
        }
        None => (0, 0, "还没扫过（先点「启动」）".into(), Default::default()),
    };
    PrepBondProbe {
        ticks,
        hits,
        why,
        rows: rows
            .into_iter()
            .map(|((round, uid), (slot, first, last))| PrepBondRow { round, uid, slot, first, last })
            .collect(),
    }
}

#[cfg(not(target_os = "windows"))]
pub fn prep_bonds_probe() -> PrepBondProbe {
    PrepBondProbe::default()
}

/// 站位表的探针（`[prep-pos]`）**已退役**（ADR-0107 §5）：判据在 2026-12-06 19:39 那一局核对过
/// —— 每位玩家每回合 `上阵 + 备战 = 干员`，上阵 2~9 枚（最满一回合 16 枚 = 9 + 7），
/// 明细直接落在 `matches\*.json` 的 `chess[].pos` / `posKnown` 里，不必再从日志抓样本。

/// 把探针攒下来的「每回合每人的首末拍」压成落盘 / 上屏用的**层数表**（纯函数，便于回归）。
///
/// 取**末拍**（离开这一回合前最后一眼 = 这一回合结束时的层数；战斗里加的那几层也算进来了）；
/// 末拍空（这一回合最后一拍恰好没读到）时退回首拍。只留「有层或有人」的槽 ——
/// 服务端每回合给整张 26 条，其余全是 0，没必要落盘。
fn bond_layers_of(
    rows: &std::collections::BTreeMap<(i32, i32), (u32, Vec<PrepBondEntry>, Vec<PrepBondEntry>)>,
) -> Vec<RecBondLayer> {
    let mut out: Vec<RecBondLayer> = Vec::new();
    for ((round, owner), (_slot, first, last)) in rows {
        let pick = if last.iter().any(|e| e.stack > 0 || e.chars > 0) { last } else { first };
        for e in pick {
            if e.stack <= 0 && e.chars <= 0 {
                continue;
            }
            out.push(RecBondLayer {
                round: *round,
                owner: *owner,
                ident: e.id,
                layer: e.stack,
                tmp: e.tmp,
                chars: e.chars,
                active: e.active,
            });
        }
    }
    out.sort_by(|a, b| {
        a.round
            .cmp(&b.round)
            .then_with(|| a.owner.cmp(&b.owner))
            .then_with(|| a.ident.cmp(&b.ident))
    });
    out
}

/// 探针出口的 `key` = 这一局的身份（场景地址，与 `RecBook.key` 同源）：探针里还是上一局的
/// 地址时**一条都不给** —— 新局刚开局、状态对象还没扫到时，绝不能把上一局的层数画到这一局。
#[cfg(target_os = "windows")]
pub fn prep_bond_layers(key: u64) -> Vec<RecBondLayer> {
    let Some(m) = PREP_BONDS.get() else { return Vec::new() };
    let g = m.lock().unwrap_or_else(|e| e.into_inner());
    if g.key != key {
        return Vec::new();
    }
    bond_layers_of(&g.rows)
}

#[cfg(not(target_os = "windows"))]
pub fn prep_bond_layers(_key: u64) -> Vec<RecBondLayer> {
    Vec::new()
}

/// `sd + off` 那个 module 的 `data`（`module.data@0x18`）
#[cfg(target_os = "windows")]
fn module_data(h: w::Handle, sd: usize, off: usize) -> Option<usize> {
    let m = w::rd_u64(h, sd + off)? as usize;
    if m == 0 {
        return None;
    }
    let d = w::rd_u64(h, m + 0x18)? as usize;
    if d == 0 {
        None
    } else {
        Some(d)
    }
}

/// 只读 `AutoChessBattleSceneData` 的**阶段头**（state / round / forceEndTs），不碰玩家 / 排期。
///
/// 扫描时用它给服务端状态对象「对身份」：同一个 phase 的 `forceEndTs` 是唯一的，
/// 堆里那几份上一局留下的旧对象对不上。
#[cfg(target_os = "windows")]
fn read_chain_head(h: w::Handle, sd: usize) -> Option<(i32, i32, i64)> {
    let state_data = module_data(h, sd, 0x28)?;
    let state = w::rd_i32(h, state_data + 0x10)?;
    let round = w::rd_i32(h, state_data + 0x14)?;
    if !((0..=9).contains(&state) || (100..=104).contains(&state)) {
        return None;
    }
    if !(0..=15).contains(&round) {
        return None;
    }
    let mut force_end = w::rd_i64(h, state_data + 0x18).unwrap_or(0);
    if force_end > 1_600_000_000_000 {
        force_end /= 1000;
    }
    Some((state, round, force_end))
}

/// 从 `AutoChessBattleSceneData` 读一整局（指针链；不扫堆）。
#[cfg(target_os = "windows")]
fn read_chain(h: w::Handle, sd: usize) -> Option<Chain> {
    // 状态：没有它就没法判阶段 / 回合 —— 刚进对局那一两拍可能还没填，交给调用方兜底
    let state_data = module_data(h, sd, 0x28)?;
    let state = w::rd_i32(h, state_data + 0x10).unwrap_or(-1);
    let round = w::rd_i32(h, state_data + 0x14).unwrap_or(-1);
    // 阶段枚举只有 0..=9 与 100..=104；读出来不在这个范围就说明**链是错的**（偏移不对 /
    // 对象被换成别的类型）—— 直接放弃，让调用方退回原来那条路，绝不把垃圾当状态画上去。
    if !((0..=9).contains(&state) || (100..=104).contains(&state)) {
        return None;
    }
    if !(0..=15).contains(&round) {
        return None;
    }
    // `forceEndTime` 是 `long`：秒或毫秒都有可能（服务端给的是秒），统一成秒
    let mut force_end = w::rd_i64(h, state_data + 0x18).unwrap_or(0);
    if force_end > 1_600_000_000_000 {
        force_end /= 1000;
    }

    // 场景（准备阶段也有：禁用盟约 / 首领 / selfIndex）
    let scene = module_data(h, sd, 0x10).and_then(|d| read_scene(h, d));

    // 出怪排期：List<RoundEnemy>（type@0x10 / key@0x18 / action@0x20 / count@0x24 / round@0x28）
    let mut rounds: BTreeMap<u32, Vec<LiveRound>> = BTreeMap::new();
    if let Some(d) = module_data(h, sd, 0x20) {
        let list = w::rd_u64(h, d + 0x10).unwrap_or(0);
        for item in list_items(h, list, 512) {
            let item = item as usize;
            let Some(kind) = w::rd_i32(h, item + 0x10) else { continue };
            let Some(key) = read_str(h, w::rd_u64(h, item + 0x18).unwrap_or(0)) else {
                continue;
            };
            let action = w::rd_i32(h, item + 0x20).unwrap_or(0);
            let count = w::rd_i32(h, item + 0x24).unwrap_or(0);
            let r = w::rd_i32(h, item + 0x28).unwrap_or(0);
            if !(1..=15).contains(&r) || !(0..=50).contains(&count) {
                continue;
            }
            // 只认敌人 id（`enemy_*`）：实机 2026-11-25 第 1 回合这里混进来过
            // `baseForceLevel` / `epDamageResistance` —— 那是 `EnemyDatabase.AttributesData`
            // 的**字段名**，画成敌人就是两张「战力 ?」的空卡（`is_enemy_key` 有说明）。
            if !is_enemy_key(&key) {
                continue;
            }
            rounds.entry(r as u32).or_default().push(LiveRound {
                key,
                count,
                action,
                kind,
            });
        }
    }
    // 和扫堆那份同一套去重口径（同一回合的 (key,type,action) 只能有一条）
    for v in rounds.values_mut() {
        v.sort_by(|a, b| {
            a.action
                .cmp(&b.action)
                .then_with(|| a.key.cmp(&b.key))
                .then_with(|| a.kind.cmp(&b.kind))
        });
        dedupe_rounds(v);
    }

    // 玩家：Dictionary<int, RunTimeScenePlayerData>（hp@0x14 / gameFinish@0x18 / shopLv@0x1C /
    // gameState@0x28 / connectStateType@0x2C）；connect 1 = ONLINE（枚举见 dump）
    let runtime_dict = module_data(h, sd, 0x30)
        .and_then(|d| w::rd_u64(h, d + 0x10))
        .filter(|p| *p != 0)
        .map(|p| p as usize);
    let mut players = Vec::new();
    if let Some(dict) = runtime_dict {
        for (_k, v) in dict_pairs(h, dict, 8) {
            // 两套布局都试：10-23 把 hp/shopLv/state 挪进了 `playerStatus@0x20`（见 `runtime_player_status`）
            let Some((uid, hp, shop_lv, finish, state, connect_raw)) = runtime_player_status(h, v as usize)
            else {
                continue;
            };
            // `connectStateType` 原始值：1 = ONLINE（LivePlayer.connect 仍用 bool，口径不变）
            players.push(LivePlayer {
                uid,
                hp,
                shop_lv,
                finish,
                state,
                connect: connect_raw == 1,
                // 客户端这条链上没有「服务端算的领袖伤害」，留给 `poll` 用服务端状态对象补
                boss_damage: 0,
            });
        }
        players.sort_by_key(|p| p.uid);
    }

    // 联防漏怪：HelpBattleData.escapedEnemyInfos@0x18（条数就是「漏 N 只」）。
    //
    // **客户端这份一直在链上**（服务端那份 `status+0x58` 要扫堆找到状态对象才有）——
    // 2026-11-30 00:08 那局 `status=false` 连了十几分钟，服务端那份读不到，整局只记到 5 只漏怪。
    //
    // ⚠️ 客户端这一版的字段顺序跟服务端那份**不一样**：实机（2026-11-30 01:16 那局）读出来
    // `0x10` 是 **enemyInstId**（210 / 261 / 313…），`0x20` 才是 isToken，`0x24` 常是 0。
    // 所以两种排布都试，`uidIndex` 不在 1..=4 就记成 0（以前把它当归属，记录里冒出一堆
    // 「漏怪 P210 / P313」的假玩家）。真身判据：`0x28` 若是 1..=4 就当 uidIndex。
    //
    // ⚠️ **召唤物条目没有敌人名字串**（2026-12-01 实机 `[settle]` 摊出来：
    // `[655617, 0, 0x6AA1A000, 0]`，`0x18` 不是 `enemy_*` 字符串）—— 以前这里
    // `read_str` 失败就 `continue`，于是**漏怪里的召唤物整条被丢掉**（用户：
    // 「漏怪中的召唤物没有统计」）。现在没有名字也收：`token=true`、`enemy` 空串，
    // 归属未知的（`owner=0`）由调用方拿「自己 337 的实例 id」反推。
    let mut chain_escapes: Vec<RecEscape> = Vec::new();
    let mut chain_note: Option<String> = None;
    if let Some(d) = module_data(h, sd, 0x50) {
        let lp = w::rd_u64(h, d + 0x18).unwrap_or(0);
        for e in list_items(h, lp, 128) {
            let e = e as usize;
            // **客户端这一版 `EscapedEnemyInfo` 的真实布局**（ADR-0153，由
            // `DataConverter.Refresh(AutoChessBattleEscapedEnemyInfo, EscapedEnemyInfo)` 反汇编钉死）：
            // `enemyInstId@0x10 · enemyId@0x18 · uidIndex@0x28 · isToken@0x2C`。
            // 以前按「服务端同构」猜 `uidIndex@0x10 / isToken@0x24`，那两格在这版里是 inst 和别的字段。
            let inst = w::rd_i32(h, e + 0x10).unwrap_or(0);
            let named = read_str(h, w::rd_u64(h, e + 0x18).unwrap_or(0))
                .filter(|s| !s.is_empty())
                .unwrap_or_default();
            let uid = w::rd_i32(h, e + 0x28).unwrap_or(0);
            let mut token = w::rd_i32(h, e + 0x2C).unwrap_or(0) != 0;
            let owner = if (1..=4).contains(&uid) {
                uid
            } else {
                // 归属认不出：**先留着**（召唤物条目就是这种），由调用方按 337 实例反推
                if chain_note.is_none() {
                    chain_note =
                        Some(format!("inst={inst} uid={uid} token={token} enemy={named:?}"));
                }
                0
            };
            if named.is_empty() {
                // 没有名字 = 召唤物 / 装置条目；实例 id 必须在，否则是噪声
                if inst <= 0 {
                    continue;
                }
                token = true;
            }
            chain_escapes.push(RecEscape {
                round: 0, // 由调用方按这一拍的回合补
                owner,
                enemy: named,
                token,
                inst,
            });
        }
    }
    let escaped = chain_escapes.len() as i32;

    Some(Chain {
        state,
        round,
        force_end,
        scene,
        rounds,
        players,
        escapes: chain_escapes,
        escapes_note: chain_note,
        escaped,
        runtime_dict,
    })
}

// ---------------------------------------------------------------------------
// 对局记录（ADR-0047）的读取
// ---------------------------------------------------------------------------

/// `Dictionary<int, T>`（T 是引用类型）的条目：`(键, 值对象)`。
///
/// ⚠️ **布局不能只看 `il2cpp.h`**。2026-11-24 01:37 的实机探针（私有取证记录）把
/// `ScenePlayerStaticData.data` 的裸字打出来是：
/// `+0x10=0x41D9C1F50（buckets） · +0x18=0x0000_0004_0000_0004（count=4 / version=4） ·
///  +0x20=0 · +0x24=0（freeList / freeCount） · +0x28=0x334A651B0（comparer） · +0x30=0 ·
///  +0x38=0（keys / values） · +0x40=0x31DC8A770（**entries**） · +0x48=0`
/// —— 这一版运行的 `Dictionary` 字段顺序是
/// `buckets · count · version · freeList · freeCount · comparer · keys · values · entries`，
/// 和 `il2cpp.h` 里 `Dictionary<int,T>` 那套（`_entries@0x18 _count@0x20`）**不一样**。
/// 那份日志里「字典没读出条目」是**探针当时的布局没对上**，不是字典空 —— 别照抄这句话当结论。
///
/// 所以这里按**候选布局表**逐个试，并且**逐条验**（count 合理、键 0..=64、值是指针）：
///   ① `count@0x18 · entries@0x40`，条目步长 0x18（实机裸字支持这一套）
///   ② `count@0x20 · entries@0x18`，步长 0x28（`il2cpp.h` 那套）
///   ③ `count@0x18 · entries@0x28`，步长 0x18（更早一版的反推）
/// 读不懂就返回空。**正式链路不依赖字典**（策略走 `band_*` 槽、布阵走形状扫），只有探针用它。
#[cfg(target_os = "windows")]
fn dict_ref_entries(h: w::Handle, dict: usize, max: usize) -> Vec<(i32, u64)> {
    crate::memread::dict_ref_entries(&LiveMem(h), dict, max)
}

/// 从 `ScenePlayerRunTimeData.data`（`dict_pairs` 那一套布局）读 4 位玩家的布阵。
///
/// 为什么改从字典读：实机探针（2026-11-24 14:3x）里按形状扫 `RunTimeScenePlayerData` 一份都没认出来
/// —— 这一版的字段顺序和 `旧版取证资料` 不一致（`+0x10` 不是 index、布阵在 `+0x28`），形状判据必错。
/// 字典的键就是**玩家序号**（1..=4），比从对象里找 index 可靠。
/// `RunTimeScenePlayerData` 里「这一位玩家的状态」。两套布局都试：
///
/// - **10-23 构建（现行）**：`playerStatus@0x20` → `RunTimeScenePlayerStatus`
///   （`index@0x10 hp@0x14 gameFinish@0x18 shopLv@0x1C … gameState@0x30 connectStateType@0x34`）；
/// - **09-24 及更早**：直接铺在 `RunTimeScenePlayerData` 上
///   （`hp@0x14 gameFinish@0x18 shopLv@0x1C gameState@0x28 connectStateType@0x2C`）。
///
/// 为什么要两套：`旧版取证资料` 是 09-24 的，而客户端 10-23 改过这一层（`私有取证脚本`
/// 从现行 `GameAssembly.dll` 读出来的就是新布局）。判断只看**自洽性**：序号 1~4、生命 0~99、
/// 商店等级 0~9 —— 旧偏移在新构建上读到的是「金币 / 指针高半段」，过不了闸。
#[cfg(target_os = "windows")]
fn runtime_player_status(h: w::Handle, va: usize) -> Option<(i32, i32, i32, bool, i32, i32)> {
    if let Some(ps) = w::rd_u64(h, va + 0x20).map(|p| p as usize).filter(|p| *p != 0) {
        let idx = w::rd_i32(h, ps + 0x10).unwrap_or(-1);
        let hp = w::rd_i32(h, ps + 0x14).unwrap_or(-1);
        let shop = w::rd_i32(h, ps + 0x1C).unwrap_or(-1);
        if (1..=4).contains(&idx) && (0..=99).contains(&hp) && (0..=9).contains(&shop) {
            return Some((
                idx,
                hp,
                shop,
                (w::rd_i32(h, ps + 0x18).unwrap_or(0) & 0xff) != 0,
                w::rd_i32(h, ps + 0x30).unwrap_or(0),
                // connectStateType 原始值（1 = ONLINE），-1 = 没读到
                w::rd_i32(h, ps + 0x34).unwrap_or(-1),
            ));
        }
    }
    let idx = w::rd_i32(h, va + 0x10)?;
    let hp = w::rd_i32(h, va + 0x14)?;
    let shop = w::rd_i32(h, va + 0x1C)?;
    if !((1..=4).contains(&idx) && (0..=99).contains(&hp) && (0..=9).contains(&shop)) {
        return None;
    }
    Some((
        idx,
        hp,
        shop,
        (w::rd_i32(h, va + 0x18).unwrap_or(0) & 0xff) != 0,
        w::rd_i32(h, va + 0x28).unwrap_or(0),
        // connectStateType 原始值（1 = ONLINE），-1 = 没读到
        w::rd_i32(h, va + 0x2C).unwrap_or(-1),
    ))
}

/// 客户端 `RunTimeScenePlayerData.shopCoin`（金币；驮兽储蓄罐金币记录用）。
///
/// 10-23 起的布局在 **`+0x14`**（`index@0x10 · shopCoin@0x14 · maxDeploymentCnt@0x18 · playerStatus@0x20`）；
/// 再早那套在 `+0x20`（`hp@0x14 · … · shopCoin@0x20`）。新旧用 `runtime_player_status` 同一条判据
/// （`playerStatus@0x20` 的序号 / 生命 / 商店等级自洽 = 新布局）；读不到 / 越界 → `None`，不猜。
#[cfg(target_os = "windows")]
fn runtime_player_coin(h: w::Handle, va: usize) -> Option<i32> {
    let new_layout = w::rd_u64(h, va + 0x20)
        .map(|p| p as usize)
        .filter(|p| *p != 0)
        .and_then(|ps| {
            let idx = w::rd_i32(h, ps + 0x10)?;
            let hp = w::rd_i32(h, ps + 0x14)?;
            let shop = w::rd_i32(h, ps + 0x1C)?;
            ((1..=4).contains(&idx) && (0..=99).contains(&hp) && (0..=9).contains(&shop)).then_some(())
        })
        .is_some();
    let coin = w::rd_i32(h, va + if new_layout { 0x14 } else { 0x20 })?;
    (0..=99_999).contains(&coin).then_some(coin)
}

#[cfg(target_os = "windows")]
fn read_players_from_dict(h: w::Handle, dict: usize) -> Vec<RecBoard> {
    let mut out = Vec::new();
    for (index, va) in dict_pairs(h, dict, 8) {
        if !(1..=4).contains(&index) {
            continue;
        }
        // `playerBattleData@0x28`（10-23 与 09-24 都在这一格，实机上一直是准的）
        let pbd = w::rd_u64(h, va as usize + 0x28).unwrap_or(0) as usize;
        let (chess, bonds) = read_player_battle(h, pbd);
        let st = runtime_player_status(h, va as usize);
        out.push(RecBoard {
            index,
            name: None,
            band: None,
            skill: read_skill_id(h, va as usize),
            hp: st.map(|x| x.1).unwrap_or(0),
            shop_lv: st.map(|x| x.2).unwrap_or(0),
            chess,
            bonds,
            connect: st.map(|x| x.5 == 1),
            connect_raw: st.map(|x| x.5).unwrap_or(-1),
            coin: runtime_player_coin(h, va as usize),
        });
    }
    out.sort_by_key(|b| b.index);
    out
}

/// 当前「指令」（`RunTimeScenePlayerData.skillStatus@0x50` → `PlayerSkillStatus.skillId@0x10`）。
///
/// 只有 10-23 构建有这一格（偏移来自 `私有取证脚本` 读现行 `GameAssembly.dll`：
/// `playerStatus@0x20 / playerBattleData@0x28 / effectEnemies@0x30 / … / skillStatus@0x50`）。
/// 09-24 那版 `+0x50` 是别的字段 → 用**形状**挡：长度 ≤ 64、可见 ASCII、且长得像
/// autochess 的 id（`skill_` / `aceffect_` / `band_` 前缀），否则当没读到，绝不往记录里写垃圾。
#[cfg(target_os = "windows")]
fn read_skill_id(h: w::Handle, va: usize) -> Option<String> {
    let sk = w::rd_u64(h, va + 0x50).filter(|p| *p != 0)? as usize;
    let s = read_str(h, w::rd_u64(h, sk + 0x10).unwrap_or(0))?;
    let ok = !s.is_empty()
        && s.len() <= 64
        && s.bytes().all(|b| b.is_ascii_graphic())
        && (s.starts_with("skill_") || s.starts_with("aceffect_") || s.starts_with("band_"));
    ok.then_some(s)
}

/// 客户端 `StaticScenePlayerData`：`index@0x10 uid@0x18 bandId@0x20 squadSlots@0x28 playerCard@0x30`；
/// `PlayerCard.nickName@0x10`。返回 `(序号, 昵称, 策略 bandId)`，按序号升序。
#[cfg(target_os = "windows")]
fn read_static_players(h: w::Handle, addrs: &[(usize, u64)]) -> Vec<(i32, Option<String>, Option<String>)> {
    let mut out: Vec<(i32, Option<String>, Option<String>)> = Vec::new();
    for &(va, _cls) in addrs {
        let index = w::rd_i32(h, va + 0x10).unwrap_or(0);
        if !(1..=4).contains(&index) {
            continue;
        }
        let band = w::rd_u64(h, va + 0x20).and_then(|s| read_str(h, s));
        let name = w::rd_u64(h, va + 0x30)
            .map(|c| c as usize)
            .and_then(|c| w::rd_u64(h, c + 0x10))
            .and_then(|s| read_str(h, s));
        out.push((index, name, band));
    }
    out.sort_by_key(|p| p.0);
    out.dedup_by_key(|p| p.0);
    out
}

/// 客户端 `PlayerBattleData`：`charChesses@0x10 equipChesses@0x18 magicChesses@0x20
/// chessPositionInfos@0x28 playerBondStatus@0x30`。
///
/// 客户端这几种棋子的 id 都是**字符串**（`chess_char_4_010_1`），比服务端那份
/// `chessIdentifier`（int）有用得多 —— 前端直接查 `autochess_chesses.json` 拿名字和头像。
#[cfg(target_os = "windows")]
fn read_player_battle(h: w::Handle, pbd: usize) -> (Vec<RecChess>, Vec<RecBond>) {
    use std::collections::HashMap;
    if pbd == 0 {
        return (Vec::new(), Vec::new());
    }
    // 站位表：`instId → position`（`ChessPositionInfo` 的 `instId@0x10 / position@0x14`）。
    // **不过滤取值**：非负 = 上阵、负数 = 备战区（ADR-0107），两种都要留着；
    // 编码（实机见过 `262152` = `(行 << 16) | 列`）界面不解，只取符号。
    let pos_entries = positions_of_list(h, w::rd_u64(h, pbd + 0x28).unwrap_or(0));
    let mut chess = Vec::new();
    // 0 干员（`CharChess`，chessId 在 +0x20）/ 1 装备 / 2 法术（`EquipChess`，chessId 在 +0x18）
    //
    // **道具装在谁身上**：`CharChess.equipSlots@0x18`（`List<int>`，元素是**装备实例的 instId**）——
    // 这是 dump 里唯一的载体关系（`EquipChess` 自己只有 `instId` / `chessId` 两个字段，
    // 没有 owner）。不在任何 `equipSlots` 里的装备 = 躺在**备战区**（还没装上）。
    // 干员先读（kind 0 的循环在最前面），所以建表时装备还没读，正好先有表再查。
    let mut carrier_of: HashMap<i32, (i32, String)> = HashMap::new();
    for c in list_items(h, w::rd_u64(h, pbd + 0x10).unwrap_or(0), 64) {
        let op_inst = w::rd_i32(h, c as usize + 0x10).unwrap_or(-1);
        let Some(op_id) = read_str(h, w::rd_u64(h, c as usize + 0x20).unwrap_or(0)) else {
            continue;
        };
        for slot in list_i32(h, w::rd_u64(h, c as usize + 0x18).unwrap_or(0), 16) {
            if slot > 0 {
                carrier_of.insert(slot, (op_inst, op_id.clone()));
            }
        }
    }
    for (off, kind) in [(0x10usize, 0i32), (0x18, 1), (0x20, 2)] {
        for c in list_items(h, w::rd_u64(h, pbd + off).unwrap_or(0), 64) {
            let inst = w::rd_i32(h, c as usize + 0x10).unwrap_or(-1);
            let id_off = if kind == 0 { 0x20 } else { 0x18 };
            let Some(id) = read_str(h, w::rd_u64(h, c as usize + id_off).unwrap_or(0)) else {
                continue;
            };
            if !id.starts_with("chess_") {
                continue;
            }
            let (carrier, carrier_id) = match carrier_of.get(&inst) {
                Some((ci, cid)) => (*ci, cid.clone()),
                None => (0, String::new()),
            };
            chess.push(RecChess {
                id,
                // 站位等这一排棋子全读出来再判（要先知道这位玩家有哪些实例，见下面的自检）
                pos: -1,
                direction: -1,
                pos_known: false,
                kind,
                inst,
                carrier,
                carrier_id,
            });
        }
    }
    // 站位**原值先无条件记进记录**（用户 2026-12-06：「position 的值记录下来，但 UI 上暂时不用体现」；
    // 2026-12-29：「朝向也要保留」）：表里有这条就把 `position` / `direction` 原样写上，
    // 不过滤、不校验 —— 存档里能查到游戏给的原始数字，以后要解网格坐标、要按朝向画，
    // 都不必再打一局。
    for c in chess.iter_mut() {
        if let Some((_, p, d)) = pos_entries.iter().find(|(i, _, _)| *i == c.inst) {
            c.pos = *p;
            c.direction = *d;
        }
    }
    // `pos_known` = 这份站位**可信**（能拿来分「上阵 / 备战区」）：
    //   ① 表里的实例必须都是**这位玩家**的棋子 —— 允许 ≤ 1/4 是卖掉 / 上一拍的残留，
    //      再多就说明这份根本不是他的站位表（读到别人的），宁可不用；
    //   ② 读成「上阵」（`pos > 0`，见 ADR-0107 §2：0 = 没摆放、负数 = 整备区）的干员要落在
    //      `1..=12` —— 上阵上限实机 8，带「人事部文档 / 记录」这类装备 +1；读出十几只
    //      上阵同样说明这一份不是站位表。
    // 两条都过才置 `pos_known`；否则它是 false，界面退回老口径「干员全画在布阵」（`splitChess`）——
    // 读不到就说读不到，不拿猜测冒充上阵。
    {
        let entry_of: HashMap<i32, i32> = pos_entries.iter().map(|(i, p, _)| (*i, *p)).collect();
        let insts: std::collections::HashSet<i32> =
            chess.iter().filter(|c| c.inst > 0).map(|c| c.inst).collect();
        let foreign = pos_entries.iter().filter(|(i, _, _)| !insts.contains(i)).count();
        let on_field = chess
            .iter()
            .filter(|c| c.kind == 0 && entry_of.get(&c.inst).map(|p| *p > 0).unwrap_or(false))
            .count();
        let ok =
            !pos_entries.is_empty() && foreign * 4 <= pos_entries.len() && (1..=12).contains(&on_field);
        if ok {
            for c in chess.iter_mut() {
                if entry_of.contains_key(&c.inst) {
                    c.pos_known = true;
                }
            }
        }
    }
    chess.sort_by(|a, b| {
        a.kind
            .cmp(&b.kind)
            // 读到站位的排前面：同一实例重复出现时，留带站位的那条
            .then_with(|| a.pos.is_negative().cmp(&b.pos.is_negative()))
            .then_with(|| a.pos.cmp(&b.pos))
            .then_with(|| a.id.cmp(&b.id))
            .then_with(|| a.inst.cmp(&b.inst))
    });
    // 去重键 = (类型, 实例)；实例没读到（≤0）的条目**不去重**（宁可多画，不许把两只并成一只）
    let mut seen: std::collections::HashSet<(i32, i32)> = std::collections::HashSet::new();
    chess.retain(|c| c.inst <= 0 || seen.insert((c.kind, c.inst)));
    // 盟约：`GarrisonBond`。槽位按 `bondId@0x10 / 人数@0x18 / 激活@0x1C / 持久层数@0x20` 读 ——
    // 键名还是老的 `stack`/`chars`（含义是人数/激活，见 `RecBond` 注释）；0x20 现在是持久层数，
    // 这里没有用它（层数以服务端为准，兜底见 ADR-0151 §3）。
    let mut bonds = Vec::new();
    for b in list_items(h, w::rd_u64(h, pbd + 0x30).unwrap_or(0), 40) {
        let Some(id) = read_str(h, w::rd_u64(h, b as usize + 0x10).unwrap_or(0)) else { continue };
        if id.is_empty() {
            continue;
        }
        bonds.push(RecBond {
            id,
            stack: w::rd_i32(h, b as usize + 0x18).unwrap_or(0),
            chars: w::rd_i32(h, b as usize + 0x1C).unwrap_or(0),
            persist: w::rd_i32(h, b as usize + 0x20).unwrap_or(0),
            tmp: w::rd_i32(h, b as usize + 0x24).unwrap_or(0),
            total: w::rd_i32(h, b as usize + 0x28).unwrap_or(0),
            active: w::rd_i32(h, b as usize + 0x1C).unwrap_or(0) != 0,
        });
    }
    bonds.sort_by(|a, b| b.stack.cmp(&a.stack).then_with(|| a.id.cmp(&b.id)));
    // 客户端给的是一整张盟约表（这一季 26 条，没人的那些是 0）：只留**有人**的，
    // 否则每拍都要推 4 × 26 条空数据（记录本还会按回合攒）
    bonds.retain(|b| b.stack > 0);
    (chess, bonds)
}

/// 客户端 `RunTimeScenePlayerData`（4 份，一人一份）：
/// `index@0x10 hp@0x14 gameFinish@0x18 shopLv@0x1C shopCoin@0x20 maxDeploymentCnt@0x24
///  gameState@0x28 connectStateType@0x2C playerBattleData@0x30`。
#[cfg(target_os = "windows")]
fn read_runtime_boards(h: w::Handle, addrs: &[(usize, u64)]) -> Vec<RecBoard> {
    let mut out = Vec::new();
    for &(va, _cls) in addrs {
        let index = w::rd_i32(h, va + 0x10).unwrap_or(0);
        if !(1..=4).contains(&index) {
            continue;
        }
        // 实机确认（2026-11-24 14:3x 探针）：布阵在 **+0x28**，不是 dump 里的 +0x30
        let pbd = w::rd_u64(h, va + 0x28).unwrap_or(0) as usize;
        let (chess, bonds) = read_player_battle(h, pbd);
        out.push(RecBoard {
            index,
            name: None,
            band: None,
            skill: read_skill_id(h, va),
            hp: w::rd_i32(h, va + 0x14).unwrap_or(0),
            shop_lv: w::rd_i32(h, va + 0x18).unwrap_or(0),
            chess,
            bonds,
            // gameState@0x28 / connectStateType@0x2C（枚举 1 = ONLINE）—— 两套布局都试
            connect: runtime_player_status(h, va).map(|x| x.5 == 1),
            connect_raw: runtime_player_status(h, va).map(|x| x.5).unwrap_or(-1),
            coin: runtime_player_coin(h, va),
        });
    }
    out.sort_by_key(|b| b.index);
    out
}

/// 召唤物实例号的高 16 位 = `AutoChessRandomEnemyAttributeData.extraEnemyIdentifier`（ADR-0153）。
///
/// 游戏自己的 `AutoChessLevelEnemyManager.GenerateHelpBattleEnemyData` 就是这么取的：
/// `movsx r14d, word ptr [rsi + 0x12]` → `AutoChessDataIndexer.GetSummonedEnemyIdByIdentifier`。
/// 样本：`2294020 = 0x230104` → 35（R6 的 `enemy_1436_dsdivi` 诡核集养者）；
/// `2490625 = 0x260101` → 38（R11 的 `enemy_1220_dzoms_2` 仁慈之触）。
fn summon_ident(inst: i32) -> i32 {
    if inst <= 0 {
        return 0;
    }
    ((inst as u32 >> 16) & 0xFFFF) as i32
}

/// 拿实例号去「标识符 → 召唤者敌人 id」表里查名字；查不到返回 `None`。
fn summon_name(map: &BTreeMap<i32, String>, inst: i32) -> Option<String> {
    let id = summon_ident(inst);
    if id <= 0 {
        return None;
    }
    map.get(&id).cloned()
}

/// `extraEnemyIdentifier → enemyKey`（整份客户端数据，进程内读一次就够）。
#[cfg(target_os = "windows")]
type SummonMap = std::sync::Arc<BTreeMap<i32, String>>;

#[cfg(target_os = "windows")]
static SUMMON_MAP: OnceLock<Mutex<Option<(u32, SummonMap)>>> = OnceLock::new();

/// 从 `AutoChessDataCenter.gameData@0x20 → AutoChessData.randomEnemyAttributeDict@0x80` 读
/// 「标识符 → 召唤者敌人 id」。
///
/// 这张表是客户端静态数据（`ListDict<string, AutoChessRandomEnemyAttributeData>`，456 条，
/// 其中 `extraEnemyIdentifier > 0` 的 48 条），按进程缓存：**只在第一次读**，之后每拍都是克隆
/// 一个 `Arc`。读不到（还没进活动 / `gameData` 未建）就返回空表，行为与改动前一致（继续显示
/// 「召唤物（未识别）」）。
#[cfg(target_os = "windows")]
fn summon_id_map(h: w::Handle, pid: u32, center: Option<usize>) -> SummonMap {
    let slot = SUMMON_MAP.get_or_init(|| Mutex::new(None));
    if let Ok(g) = slot.lock() {
        if let Some((p, m)) = g.as_ref() {
            if *p == pid {
                return std::sync::Arc::clone(m);
            }
        }
    }
    let mut map = BTreeMap::new();
    if let Some(c) = center {
        let game = w::rd_u64(h, c + 0x20).unwrap_or(0) as usize;
        if game != 0 {
            let ld = w::rd_u64(h, game + 0x80).unwrap_or(0) as usize;
            if ld != 0 {
                let n = w::rd_i32(h, ld + 0x18).unwrap_or(0);
                let arr = w::rd_u64(h, ld + 0x10).unwrap_or(0) as usize;
                if arr != 0 && (0..=4096).contains(&n) {
                    for i in 0..n as usize {
                        // `KeyValuePair<string, AutoChessRandomEnemyAttributeData>`：键 8 + 值指针 8
                        let e = arr + 0x20 + i * 16;
                        let Some(v) = w::rd_u64(h, e + 8) else {
                            continue;
                        };
                        let v = v as usize;
                        if v == 0 {
                            continue;
                        }
                        let Some(ident) = w::rd_i32(h, v + 0x1c) else {
                            continue;
                        };
                        if ident <= 0 {
                            continue;
                        }
                        let key = w::rd_u64(h, v + 0x10)
                            .and_then(|p| read_str(h, p))
                            .filter(|s| s.starts_with("enemy_"));
                        if let Some(key) = key {
                            map.insert(ident, key);
                        }
                    }
                }
            }
        }
    }
    let arc = std::sync::Arc::new(map);
    // 只缓存**读到了**的那份：活动数据还没建出来时留空，下一拍再试（不然整个进程都空着）
    if !arc.is_empty() {
        if let Ok(mut g) = slot.lock() {
            *g = Some((pid, std::sync::Arc::clone(&arc)));
        }
    }
    arc
}

/// 漏怪明细（`helpBattleInfo.escapedEnemies`，`AutoChessBattleEscapedEnemyInfo`）：
/// `ownerPlayerIndex@0x10 enemyId@0x18 enemyInstId@0x20 isToken@0x24`。
#[cfg(target_os = "windows")]
fn read_escapes(h: w::Handle, status_va: usize, round: i32) -> Vec<RecEscape> {
    let mut out = Vec::new();
    let hbi = w::rd_u64(h, status_va + 0x58).unwrap_or(0);
    if hbi == 0 {
        return out;
    }
    for e in list_items(h, w::rd_u64(h, hbi as usize + 0x10).unwrap_or(0), 128) {
        let e = e as usize;
        // 召唤物条目 `enemyId` 是空串（ADR-0153）：没有名字也收，只要实例号在；
        // 名字由调用方按 `inst >> 16` 查表补。以前 `read_str` 失败就丢，服务端这份的召唤物整条消失。
        let enemy = read_str(h, w::rd_u64(h, e + 0x18).unwrap_or(0))
            .filter(|s| !s.is_empty())
            .unwrap_or_default();
        let inst = w::rd_i32(h, e + 0x20).unwrap_or(0);
        if enemy.is_empty() && inst <= 0 {
            continue;
        }
        out.push(RecEscape {
            round,
            owner: w::rd_i32(h, e + 0x10).unwrap_or(0),
            token: w::rd_i32(h, e + 0x24).unwrap_or(0) != 0 || enemy.is_empty(),
            enemy,
            inst,
        });
    }
    out
}

/// 「值恰好是 `target`」的所有 8 字节槽（探针的 `up()` 与这里的爬升共用）。
#[cfg(target_os = "windows")]
fn slots_holding(h: w::Handle, part: &[(usize, usize)], target: u64) -> Vec<usize> {
    let mut out = Vec::new();
    for v in for_each_chunk(h, part, |hh, p| {
        let mut buf = vec![0u8; CHUNK];
        let mut v = Vec::new();
        for &(base, size) in p {
            let mut off = 0usize;
            while off + 8 <= size {
                let n = (CHUNK.min(size - off)) & !7;
                if n == 0 {
                    break;
                }
                let Some(got) = w::read(hh, base + off, &mut buf[..n]) else {
                    off += n;
                    continue;
                };
                let got = got & !7;
                let mut q = 0usize;
                while q < got {
                    if u64::from_le_bytes(buf[q..q + 8].try_into().unwrap()) == target {
                        v.push(base + off + q);
                    }
                    q += 8;
                }
                off += n;
            }
        }
        v
    }) {
        if out.len() < 64 {
            out.push(v);
        }
    }
    out.truncate(64);
    out
}

/// `SceneGameData` → `AutoChessSceneGameData`（`data@0x18`）→ `AutoChessBattleSceneData`
/// （`sceneGameData@0x10`）：**唯一**能拿到 `playerRunTimeData` 字典的路（ADR-0047 §4）。
#[cfg(target_os = "windows")]
fn find_battle_scene(
    h: w::Handle,
    scene_va: usize,
    all: &[(usize, usize)],
) -> Option<usize> {
    // **先窄后宽**（ADR-0137 §6.5）：父对象一般和子对象分在同一片堆里，先在「scene 所在区段
    // ±24 MB」里爬一次，通常几百毫秒就够；找不到才回到整堆（3.7 GB × 2 ≈ 7 s）。
    // 冷启动那一趟全量扫是唯一走「宽」的场合，能省一次是几十秒里的几秒。
    let near = widen_regions(&regions_of(&[scene_va], all), 24 * 1024 * 1024, all);
    if !near.is_empty() && near.len() < all.len() {
        if let Some(sd) = climb_to_battle_scene(h, scene_va, &near) {
            return Some(sd);
        }
    }
    climb_to_battle_scene(h, scene_va, all)
}

/// `find_battle_scene` 的一趟爬升：在给定区段里找「谁指着 scene」→「谁指着那个 module」。
#[cfg(target_os = "windows")]
fn climb_to_battle_scene(h: w::Handle, scene_va: usize, scope: &[(usize, usize)]) -> Option<usize> {
    for slot in slots_holding(h, scope, scene_va as u64) {
        let Some(module) = slot.checked_sub(0x18) else { continue };
        let name = w::class_name(h, w::rd_u64(h, module).unwrap_or(0));
        if name.as_deref() != Some("AutoChessSceneGameData") {
            continue;
        }
        for slot2 in slots_holding(h, scope, module as u64) {
            let Some(sd) = slot2.checked_sub(0x10) else { continue };
            if w::class_name(h, w::rd_u64(h, sd).unwrap_or(0)).as_deref()
                == Some("AutoChessBattleSceneData")
            {
                return Some(sd);
            }
        }
    }
    None
}

/// 根对象（`AutoChessBattleSceneData`）被客户端重建时的**就地重定位**。
///
/// 客户端每回合 / 每次换阶段都会重建这个根对象，地址一变，缓存里那份就失效了 —— 以前一律
/// 整包重扫（实测平均 4.3 s、最慢 20 s），用户看到的就是「每回合都在重扫、这几秒没数据」。
/// 这里只扫**旧地址附近 ±32 MB** 的堆段，找指向 `SceneGameData` 的槽再核类名，通常几百毫秒。
#[cfg(target_os = "windows")]
fn relocate_root(h: w::Handle, old_sd: usize, scene_va: usize) -> Option<usize> {
    if old_sd == 0 || scene_va == 0 {
        return None;
    }
    let all = w::regions(h);
    let hint: Vec<(usize, usize)> = all
        .iter()
        .copied()
        .filter(|(b, s)| old_sd >= *b && old_sd < b + s)
        .collect();
    if hint.is_empty() {
        return None;
    }
    let win = widen_regions(&hint, 32 * 1024 * 1024, &all);
    find_battle_scene(h, scene_va, &win)
}

/// `AutoChessBattleSceneData.playerRunTimeData@0x30` → 模块(`data@0x18`) → 字典(`+0x10`)。
#[cfg(target_os = "windows")]
fn runtime_dict_of(h: w::Handle, sd: usize) -> Option<usize> {
    let module = w::rd_u64(h, sd + 0x30)? as usize;
    if module == 0 {
        return None;
    }
    let data = w::rd_u64(h, module + 0x18)? as usize;
    if data == 0 {
        return None;
    }
    let dict = w::rd_u64(h, data + 0x10)? as usize;
    if dict == 0 {
        None
    } else {
        Some(dict)
    }
}

/// 从「指向字符串的槽」里找客户端 `StaticScenePlayerData`（槽 = `bandId` 字段，对象 = 槽 − 0x20）。
#[cfg(target_os = "windows")]
fn find_static_players(h: w::Handle, hits: &[usize]) -> Vec<(usize, u64)> {
    use std::collections::{HashMap, HashSet};
    let mut classes: HashMap<u64, Option<String>> = HashMap::new();
    let mut seen: HashSet<usize> = HashSet::new();
    let mut out: Vec<(usize, u64)> = Vec::new();
    for &p in hits.iter().take(400_000) {
        let Some(obj) = p.checked_sub(0x20) else { continue };
        if !seen.insert(obj) {
            continue;
        }
        let Some(cls) = w::rd_u64(h, obj) else { continue };
        let name = classes.entry(cls).or_insert_with(|| w::class_name(h, cls));
        if name.as_deref() != Some("StaticScenePlayerData") {
            continue;
        }
        // 键验一遍：序号 1..=4，而且 `bandId` 真的以 `band_` 开头（槽里那个可能是别的字段）
        let ok_index = w::rd_i32(h, obj + 0x10).map(|i| (1..=4).contains(&i)).unwrap_or(false);
        let ok_band = w::rd_u64(h, obj + 0x20)
            .and_then(|s| read_str(h, s))
            .map(|s| s.starts_with("band_"))
            .unwrap_or(false);
        if ok_index && ok_band {
            out.push((obj, cls));
        }
    }
    out
}

/// 成本：类名只解**每个类一次**（不是每个候选一次），所以几千个类也只要几万次点读。
#[cfg(target_os = "windows")]
fn find_instances_by_class(
    h: w::Handle,
    part: &[(usize, usize)],
    meta_lo: u64,
    meta_hi: u64,
    needle: &str,
    max_inst: usize,
) -> (Vec<(usize, u64)>, usize) {
    use std::collections::HashMap;
    let mut buf = vec![0u8; CHUNK];
    let mut by_cls: HashMap<u64, Vec<usize>> = HashMap::new();
    for &(base, size) in part {
        let mut off = 0usize;
        while off + 8 <= size {
            let n = (CHUNK.min(size - off)) & !7;
            if n == 0 {
                break;
            }
            let Some(got) = w::read(h, base + off, &mut buf[..n]) else {
                off += n;
                continue;
            };
            let got = got & !7;
            let mut p = 0usize;
            while p < got {
                let w0 = u64::from_le_bytes(buf[p..p + 8].try_into().unwrap());
                if w0 >= meta_lo && w0 <= meta_hi {
                    let slot = by_cls.entry(w0).or_default();
                    if slot.len() < max_inst {
                        slot.push(base + off + p);
                    }
                }
                p += 8;
            }
            off += n;
        }
    }
    let classes = by_cls.len();
    let mut out = Vec::new();
    for (cls, vas) in by_cls {
        let Some(name) = w::class_name(h, cls) else { continue };
        if !name.contains(needle) {
            continue;
        }
        for va in vas {
            out.push((va, cls));
        }
    }
    (out, classes)
}

/// 堆里 ASCII 的 `needle`（il2cpp 的类名串是 ASCII + NUL，不是 UTF-16）。
#[cfg(target_os = "windows")]
fn ascii_hits(h: w::Handle, part: &[(usize, usize)], needle: &[u8]) -> Vec<u64> {
    let mut buf = vec![0u8; CHUNK];
    let mut out = Vec::new();
    for &(base, size) in part {
        let mut off = 0usize;
        while off < size {
            let n = CHUNK.min(size - off);
            let Some(got) = w::read(h, base + off, &mut buf[..n]) else {
                off += n;
                continue;
            };
            let mut i = 0usize;
            while i + needle.len() <= got {
                if buf[i] == needle[0] && &buf[i..i + needle.len()] == needle {
                    out.push((base + off + i) as u64);
                    i += needle.len();
                } else {
                    i += 1;
                }
            }
            off += n;
        }
    }
    out
}

/// 由「类名串地址」反推 `Il2CppClass`：名字写在 `cls+0x10`，所以 **cls = 槽 − 0x10**，
/// 再核一次 `rd_u64(cls+0x10) == 串地址`（防止别的结构里也有这个指针）。
#[cfg(target_os = "windows")]
fn class_from_name(h: w::Handle, part: &[(usize, usize)], name: &str) -> Vec<u64> {
    let mut needle = name.as_bytes().to_vec();
    needle.push(0);
    let mut out: Vec<u64> = Vec::new();
    for str_va in ascii_hits(h, part, &needle) {
        // 找「值 == str_va」的 8 字节槽：一个个 8 字节读太贵，这里改用 hits_in 的思路不划算，
        // 直接暴力扫也行 —— 但要扫两遍堆。所以只在名字串附近反查：
        // il2cpp 的 TypeInfo 与名字串都在同一片元数据里，±64 MB 足够。
        let lo = str_va.saturating_sub(0x0400_0000);
        let hi = str_va.saturating_add(0x0400_0000);
        let slots = for_each_chunk(h, part, |hh, p| {
            let mut v = Vec::new();
            let mut buf = vec![0u8; CHUNK];
            for &(base, size) in p {
                let mut off = 0usize;
                while off + 8 <= size {
                    let n = (CHUNK.min(size - off)) & !7;
                    if n == 0 {
                        break;
                    }
                    let Some(got) = w::read(hh, base + off, &mut buf[..n]) else {
                        off += n;
                        continue;
                    };
                    let got = got & !7;
                    let mut q = 0usize;
                    while q < got {
                        let w0 = u64::from_le_bytes(buf[q..q + 8].try_into().unwrap());
                        if w0 == str_va {
                            let va = (base + off + q) as u64;
                            if va > 0x10 && va < hi + 0x4000_0000 && va > lo.saturating_sub(0x4000_0000) {
                                v.push(va);
                            }
                        }
                        q += 8;
                    }
                    off += n;
                }
            }
            v
        });
        for slot in slots.into_iter().take(64) {
            let Some(cls) = slot.checked_sub(0x10) else { continue };
            if w::rd_u64(h, cls as usize + 0x10) == Some(str_va) && !out.contains(&cls) {
                out.push(cls);
            }
        }
    }
    out
}

/// 按名字找类，但**名字串和类结构可以住在不同区段**。
///
/// 为什么需要它（ADR-0149）：`class_from_name` / `class_from_name_near` 都要求
/// 「名字串 + 类结构」在同一次 `part` 扫描里，而实测 `AutoChessBattleSceneStatus` 的
/// 名字串在**映射区段**（`global-metadata.dat`）、类结构在**私有堆**，且两者相距约 1 GB ——
/// 2026-12-10 两次实机都是 `类=0`。拆开之后：映射区段约 1 GB、私有堆约 4 GB，各扫一遍。
#[cfg(target_os = "windows")]
fn class_from_name_split(
    h: w::Handle,
    string_scope: &[(usize, usize)],
    slot_scope: &[(usize, usize)],
    name: &str,
) -> Vec<u64> {
    let mut needle = name.as_bytes().to_vec();
    needle.push(0);
    // 名字串一般只有一两处：用 Vec 逐项比较，别用 HashSet —— 500M 个槽每个都做一次哈希，
    // 2026-12-10 05:14 实测第一次全量被这一步拖到 27 s（ADR-0149/0150 的引导）。
    let strs: Vec<u64> = ascii_hits(h, string_scope, &needle)
        .into_iter()
        .map(|v| v as u64)
        .collect();
    if strs.is_empty() {
        return Vec::new();
    }
    let mut slots: Vec<u64> = Vec::new();
    for v in for_each_chunk(h, slot_scope, |hh, part| {
        let mut v = Vec::new();
        let mut buf = vec![0u8; CHUNK];
        for &(base, size) in part {
            let mut off = 0usize;
            while off + 8 <= size {
                let n = (CHUNK.min(size - off)) & !7;
                if n == 0 {
                    break;
                }
                let Some(got) = w::read(hh, base + off, &mut buf[..n]) else {
                    off += n;
                    continue;
                };
                let got = got & !7;
                let mut q = 0usize;
                while q < got {
                    let w0 = u64::from_le_bytes(buf[q..q + 8].try_into().unwrap());
                    if strs.contains(&w0) {
                        v.push((base + off + q) as u64);
                    }
                    q += 8;
                }
                off += n;
            }
        }
        v
    }) {
        slots.push(v);
    }
    let mut out: Vec<u64> = Vec::new();
    for slot in slots.into_iter().take(64) {
        let Some(cls) = slot.checked_sub(0x10) else { continue };
        // 槽只是「值 == 名字串地址」，它所在对象未必是类结构：用类名再验一次
        if w::class_name(h, cls).as_deref() == Some(name) && !out.contains(&cls) {
            out.push(cls);
        }
    }
    out
}

/// 一次扫描收多个名字串（ADR-0152）：每个 chunk 里对每个 needle 各 find 一遍。
/// （与 `ascii_hits_multi` 分开：那个给普查用、返回名字；这里要 needle 下标，且只找少数几个串。）
#[cfg(target_os = "windows")]
fn ascii_hits_multi_names(
    h: w::Handle,
    part: &[(usize, usize)],
    needles: &[Vec<u8>],
) -> Vec<(u64, usize)> {
    let mut buf = vec![0u8; CHUNK];
    let mut out = Vec::new();
    for &(base, size) in part {
        let mut off = 0usize;
        while off < size {
            let n = CHUNK.min(size - off);
            let Some(got) = w::read(h, base + off, &mut buf[..n]) else {
                off += n;
                continue;
            };
            for (idx, needle) in needles.iter().enumerate() {
                let mut i = 0usize;
                while i + needle.len() <= got {
                    if buf[i] == needle[0] && &buf[i..i + needle.len()] == needle {
                        out.push(((base + off + i) as u64, idx));
                        i += needle.len();
                    } else {
                        i += 1;
                    }
                }
            }
            off += n;
        }
    }
    out
}

/// 按名字一次认多个类（ADR-0152）：名字串在映射区找、类结构在私有堆里一次扫完。
///
/// 返回 `(Il2CppClass*, names 下标)`。判据与 `class_from_name_split` 相同：
/// 槽 − 0x10 是类结构，`cls+0x10` 必须指回这个名字串，且 `class_name` 读出来一致。
#[cfg(target_os = "windows")]
fn class_from_names_split(
    h: w::Handle,
    string_scope: &[(usize, usize)],
    slot_scope: &[(usize, usize)],
    names: &[&str],
) -> Vec<(u64, usize)> {
    let needles: Vec<Vec<u8>> = names
        .iter()
        .map(|n| {
            let mut v = n.as_bytes().to_vec();
            v.push(0);
            v
        })
        .collect();
    let str_hits = ascii_hits_multi_names(h, string_scope, &needles);
    if str_hits.is_empty() {
        return Vec::new();
    }
    let mut vals: Vec<u64> = Vec::new();
    for (v, _) in &str_hits {
        if !vals.contains(v) {
            vals.push(*v);
        }
    }
    let slots: Vec<(u64, u64)> = for_each_chunk(h, slot_scope, |hh, part| {
        let mut v = Vec::new();
        let mut buf = vec![0u8; CHUNK];
        for &(base, size) in part {
            let mut off = 0usize;
            while off + 8 <= size {
                let n = (CHUNK.min(size - off)) & !7;
                if n == 0 {
                    break;
                }
                let Some(got) = w::read(hh, base + off, &mut buf[..n]) else {
                    off += n;
                    continue;
                };
                let got = got & !7;
                let mut q = 0usize;
                while q < got {
                    let w0 = u64::from_le_bytes(buf[q..q + 8].try_into().unwrap());
                    if vals.contains(&w0) {
                        v.push(((base + off + q) as u64, w0));
                    }
                    q += 8;
                }
                off += n;
            }
        }
        v
    });
    let mut out: Vec<(u64, usize)> = Vec::new();
    for (slot, str_va) in slots.into_iter().take(256) {
        let Some(cls) = slot.checked_sub(0x10) else { continue };
        if w::rd_u64(h, cls as usize + 0x10) != Some(str_va) {
            continue;
        }
        let Some(idx) = str_hits.iter().find(|(v, _)| *v == str_va).map(|(_, i)| *i) else {
            continue;
        };
        if w::class_name(h, cls).as_deref() != Some(names[idx]) {
            continue;
        }
        if !out.iter().any(|(c, _)| *c == cls) {
            out.push((cls, idx));
        }
    }
    out
}

/// 由协议对象取 status：302 读 `+0x18`，300 读 `+0x18+0x48`（ADR-0152）。
#[cfg(target_os = "windows")]
fn status_from_proto(h: w::Handle, proto: usize, proto_cls: u64, is_allstate: bool) -> Option<(usize, u64)> {
    if w::rd_u64(h, proto) != Some(proto_cls) {
        return None;
    }
    let off = if is_allstate { ALLSTATE_STATUS_OFF } else { PROTO_STATUS_OFF };
    let sv = w::rd_u64(h, proto + off)?;
    if sv == 0 {
        return None;
    }
    let sva = sv as usize;
    let cls = w::rd_u64(h, sva)?;
    if is_status_class(h, cls) {
        Some((sva, cls))
    } else {
        None
    }
}

/// 元数据里的 C 字符串（类名 / 命名空间）：`Il2CppClass+0x10` 指向它。
///
/// ⚠️ 不能用 `MemSource::string` —— 那个读的是 il2cpp `String` 对象（头像的昵称那类），
/// 类名指针是裸 `const char*`，按字符串对象解会永远解不出来。
#[cfg(any(target_os = "windows", test))]
fn cstr_in<S: crate::memread::MemSource + ?Sized>(src: &S, va: u64, max: usize) -> Option<String> {
    if va == 0 || !(0x1_0000..0x8000_0000_0000).contains(&va) {
        return None;
    }
    let mut buf = vec![0u8; max];
    let got = src.read(va as usize, &mut buf)?;
    let end = buf[..got].iter().position(|&c| c == 0)?;
    if end == 0 || !buf[..end].iter().all(|&c| (0x20..0x7f).contains(&c)) {
        return None;
    }
    Some(String::from_utf8_lossy(&buf[..end]).to_string())
}

/// 由**服务静态单例链**取当前 `AutoChessBattleSceneStatus`（ADR-0247）。
///
/// 全程 O(1) 字段读，只有最后在协议列表里按类名找 `ChangeStatusDn` 要遍历几十项。
/// `ServiceCoreBase<T>` 的 `<s_instance>` 静态字段是服务入口，沿
/// 服务 → 模式 → 战斗服务 → 消息处理器 → 协议套件 → 协议列表 → `ChangeStatusDn.sceneStatus`
/// 直接点读到当前状态对象；客户端每回合重建状态对象，所以链取到的总是最新那份。
///
/// 返回值已经过采用闸门（状态类名、两个 List 都在、未过期、不是上一局）；
/// 任一环读不出 / 对不上就 `None`，调用方回退到协议锚点 / 提示扫描 / 全量扫描。
#[cfg(any(target_os = "windows", test))]
fn status_from_service_chain_in<S: crate::memread::MemSource + ?Sized>(
    src: &S,
    service_class: u64,
    proto_class: u64,
    allstate_class: u64,
    now: i64,
    match_start: i64,
) -> Option<(usize, u64)> {
    use crate::memread::{list_items, list_size, rd_i32, rd_u64};
    if service_class == 0 {
        return None;
    }
    let rd = |va: usize| rd_u64(src, va).unwrap_or(0);
    // AutoChessService 类 → ServiceBase → ServiceCoreBase（带 <s_instance> 的静态字段）
    let svc_cls = service_class as usize;
    let service_base = rd(svc_cls + 0x58) as usize;
    let core_base = rd(service_base + 0x58) as usize;
    let static_fields = rd(core_base + 0xB8) as usize;
    if static_fields == 0 {
        return None;
    }
    let svc = rd(static_fields) as usize;
    if svc == 0 || rd(svc) != service_class {
        return None;
    }
    let mode = rd(svc + 0x28) as usize;
    let battle_svr = rd(mode + 0x28) as usize;
    let processor = rd(battle_svr + 0x38) as usize;
    let protocol_suit = rd(processor + 0x18) as usize;
    let list = rd(protocol_suit + 0x18) as usize;
    if list == 0 {
        return None;
    }

    let class_name = |cls: u64| -> String {
        if cls == 0 {
            return String::new();
        }
        rd_u64(src, cls as usize + 0x10)
            .and_then(|p| cstr_in(src, p, 96))
            .unwrap_or_default()
    };

    let mut current = None;
    let mut initial = None;
    for item in list_items(src, list as u64, 512) {
        let item = item as usize;
        let cls = rd(item);
        if cls == 0 {
            continue;
        }
        // 类指针已知时直接比较；还不知道（旧缓存 / 首次）时退一步按类名认。
        let is_current = if proto_class != 0 {
            cls == proto_class
        } else {
            class_name(cls) == "AutoChessBattleSceneChangeStatusDn"
        };
        let is_initial = if allstate_class != 0 {
            cls == allstate_class
        } else {
            class_name(cls) == "AutoChessBattleSceneAllStateSyncDn"
        };
        if is_current {
            let sv = rd(item + PROTO_STATUS_OFF) as usize;
            if sv != 0 {
                current = Some(sv);
            }
        } else if is_initial {
            let sv = rd(item + ALLSTATE_STATUS_OFF) as usize;
            if sv != 0 {
                initial = Some(sv);
            }
        }
    }
    let mut cands: Vec<usize> = Vec::new();
    if let Some(va) = current {
        cands.push(va);
    }
    if let Some(va) = initial {
        if !cands.contains(&va) {
            cands.push(va);
        }
    }
    for va in cands {
        let cls = rd(va);
        if class_name(cls) != "AutoChessBattleSceneStatus" {
            continue;
        }
        let Some(state) = rd_i32(src, va + 0x14) else { continue };
        let Some(_round) = rd_i32(src, va + 0x18) else { continue };
        let Some(force_end) = rd_u64(src, va + 0x20).map(|v| v as i64) else { continue };
        let players_lp = rd(va + 0x28) as u64;
        let enemies_lp = rd(va + 0x30) as u64;
        if list_size(src, players_lp).is_none() || list_size(src, enemies_lp).is_none() {
            continue;
        }
        if stale_status_at(state, force_end, now)
            || status_before_match(state, force_end, now, match_start)
        {
            continue;
        }
        return Some((va, cls));
    }
    None
}

#[cfg(target_os = "windows")]
fn status_from_service_chain(h: w::Handle) -> Option<(usize, u64)> {
    status_from_service_chain_in(
        &LiveMem(h),
        SERVICE_CLASS.load(Ordering::SeqCst),
        PROTO_CLASS.load(Ordering::SeqCst),
        ALLSTATE_CLASS.load(Ordering::SeqCst),
        now_secs(),
        MATCH_START_AT.load(Ordering::SeqCst),
    )
}

/// 同 `class_from_name`，但找到名字串之后**只扫「串地址 ±64 MB」的区段**去找指向它的槽。
///
/// 为什么要另写一个：镜像 / 映射区段可能有 GB 级，`class_from_name` 每命中一个名字串就把
/// 全部区段重扫一遍；P0 探针扫的是 `MEM_IMAGE + MEM_MAPPED`（比私有堆大得多），
/// 命中几个串就是几 GB。限制在串附近后，最差也只是 128 MB / 命中。
#[cfg(target_os = "windows")]
fn class_from_name_near(h: w::Handle, part: &[(usize, usize)], name: &str) -> Vec<u64> {
    let mut needle = name.as_bytes().to_vec();
    needle.push(0);
    let mut out: Vec<u64> = Vec::new();
    for str_va in ascii_hits(h, part, &needle) {
        let lo = str_va.saturating_sub(0x0400_0000);
        let hi = str_va.saturating_add(0x0400_0000);
        let sub: Vec<(usize, usize)> = part
            .iter()
            .copied()
            .filter(|&(b, s)| (b as u64) < hi && (b as u64) + (s as u64) > lo)
            .collect();
        let slots = for_each_chunk(h, &sub, |hh, p| {
            let mut v = Vec::new();
            let mut buf = vec![0u8; CHUNK];
            for &(base, size) in p {
                let mut off = 0usize;
                while off + 8 <= size {
                    let n = (CHUNK.min(size - off)) & !7;
                    if n == 0 {
                        break;
                    }
                    let Some(got) = w::read(hh, base + off, &mut buf[..n]) else {
                        off += n;
                        continue;
                    };
                    let got = got & !7;
                    let mut q = 0usize;
                    while q < got {
                        let w0 = u64::from_le_bytes(buf[q..q + 8].try_into().unwrap());
                        if w0 == str_va {
                            v.push((base + off + q) as u64);
                        }
                        q += 8;
                    }
                    off += n;
                }
            }
            v
        });
        for slot in slots.into_iter().take(64) {
            let Some(cls) = slot.checked_sub(0x10) else { continue };
            if w::rd_u64(h, cls as usize + 0x10) == Some(str_va) && !out.contains(&cls) {
                out.push(cls);
            }
        }
    }
    out
}

/// 扫一遍堆，找「对象首字 ∈ `classes`」的实例：给「一次找好几个类」用（相机探针找插件）。
///
/// 逐个类各扫一遍 = 几倍的全堆 I/O（3.6 GB × 类数），这里一遍收工。
#[cfg(target_os = "windows")]
fn instances_of_any(
    h: w::Handle,
    part: &[(usize, usize)],
    classes: &[u64],
    max: usize,
) -> Vec<(usize, u64)> {
    let mut out: Vec<(usize, u64)> = Vec::new();
    if classes.is_empty() {
        return out;
    }
    for v in for_each_chunk(h, part, |hh, p| {
        let mut buf = vec![0u8; CHUNK];
        let mut v: Vec<(usize, u64)> = Vec::new();
        for &(base, size) in p {
            let mut off = 0usize;
            while off + 8 <= size {
                let n = (CHUNK.min(size - off)) & !7;
                if n == 0 {
                    break;
                }
                let Some(got) = w::read(hh, base + off, &mut buf[..n]) else {
                    off += n;
                    continue;
                };
                let got = got & !7;
                let mut q = 0usize;
                while q < got {
                    let w0 = u64::from_le_bytes(buf[q..q + 8].try_into().unwrap());
                    if classes.contains(&w0) {
                        v.push((base + off + q, w0));
                    }
                    q += 8;
                }
                off += n;
            }
        }
        v
    }) {
        if out.len() < max {
            out.push(v);
        }
    }
    out.truncate(max);
    out
}

/// 扫「对象首字 == cls」找实例（类指针是精确值，8 字节比较，没有形状假设）。
#[cfg(target_os = "windows")]
fn instances_of_class(h: w::Handle, part: &[(usize, usize)], cls: u64, max: usize) -> Vec<usize> {    let mut out: Vec<usize> = Vec::new();
    for v in for_each_chunk(h, part, |hh, p| {
        let mut buf = vec![0u8; CHUNK];
        let mut v = Vec::new();
        for &(base, size) in p {
            let mut off = 0usize;
            while off + 8 <= size {
                let n = (CHUNK.min(size - off)) & !7;
                if n == 0 {
                    break;
                }
                let Some(got) = w::read(hh, base + off, &mut buf[..n]) else {
                    off += n;
                    continue;
                };
                let got = got & !7;
                let mut q = 0usize;
                while q < got {
                    let w0 = u64::from_le_bytes(buf[q..q + 8].try_into().unwrap());
                    if w0 == cls {
                        v.push(base + off + q);
                    }
                    q += 8;
                }
                off += n;
            }
        }
        v
    }) {
        if out.len() < max {
            out.push(v);
        }
    }
    out.truncate(max);
    out
}

/// 把**生产那条路**完整跑一遍（爬升 → 字典 → 4 位玩家的布阵），探针里直接用。
#[cfg(target_os = "windows")]
fn probe_production_path(h: w::Handle, regions: &[(usize, usize)], found: &[(String, usize)]) -> String {
    let Some((_, scene_va)) = found.iter().find(|(n, _)| n == "SceneGameData") else {
        return "没有 SceneGameData，跳过".into();
    };
    let Some(sd) = find_battle_scene(h, *scene_va, regions) else {
        return "爬升失败：没找到 AutoChessBattleSceneData".into();
    };
    let Some(dict) = runtime_dict_of(h, sd) else {
        return format!("AutoChessBattleSceneData @0x{sd:X} 没有 playerRunTimeData 字典");
    };
    let mut out = format!("BattleSceneData @0x{sd:X} · dict @0x{dict:X}\n");
    for b in read_players_from_dict(h, dict) {
        out.push_str(&format!("        玩家 {} hp={} 商店={} 布阵{}条 盟约{}条\n",
            b.index, b.hp, b.shop_lv, b.chess.len(), b.bonds.len()));
        let ids: Vec<&str> = b.chess.iter().map(|c| c.id.as_str()).take(4).collect();
        out.push_str(&format!("          棋子示例 {ids:?}\n"));
    }
    out
}

/// 把一个对象的指针字段挨个当「列表」试：里面装的是 `CharChess` / `GarrisonBond` 就打印出来。
/// 用途：字段偏移和 dump 对不上时，按**内容**把布阵认出来（ADR-0047 的实机兜底）。
#[cfg(target_os = "windows")]
fn probe_lists(h: w::Handle, obj: usize, label: &str, out: &mut String) {
    for off in (0x18..=0x58usize).step_by(8) {
        let Some(p) = w::rd_u64(h, obj + off) else { continue };
        if !(0x1_0000..0x8000_0000_0000).contains(&p) || p & 7 != 0 {
            continue;
        }
        for sub in (0x10..=0x38usize).step_by(8) {
            let Some(lst) = w::rd_u64(h, p as usize + sub) else { continue };
            let Some(n) = list_size(h, lst) else { continue };
            if !(1..=64).contains(&n) {
                continue;
            }
            let items = list_items(h, lst, 3);
            let mut names: Vec<String> = Vec::new();
            for it in items {
                let cls = w::rd_u64(h, it as usize).unwrap_or(0);
                names.push(w::class_name(h, cls).unwrap_or_else(|| format!("0x{cls:X}")));
            }
            out.push_str(&format!(
                "      {label} +{off:#x} → 对象 0x{p:X} 的 +{sub:#x} 是 List（{n} 条，元素类名 {names:?}）\n"
            ));
        }
    }
}

/// `Dictionary<int, T>` 在**这一版运行时**的真实布局（2026-11-24 实机探针确认）：
///
/// ```text
/// dict + 0x10 → 数组（`_size@+0x18`，条目从 `+0x20` 起、**每 0x10 一对**）
///              条目 = [键 @+0, 值 @+8]（键是 8 字节的 int 槽，不是 hashCode/next 那套）
/// dict + 0x18 → count(低 4) / version(高 4) · +0x20 freeList · +0x24 freeCount ·
///               +0x28 comparer · +0x30 keys · +0x38 values · +0x40 常量 · +0x48 syncRoot
/// ```
///
/// 实机裸字（`playerStaticData.data`）：`arr.len=4`，`data[0..6] = 1, 0x2D8937460, 2, 0x2D89373C0, 3, ...`
/// —— 键值直接交错，没有 .NET 那套 `Entry{hashCode,next,key,value}`。
#[cfg(target_os = "windows")]
fn dict_pairs(h: w::Handle, dict: usize, max: usize) -> Vec<(i32, u64)> {
    crate::memread::dict_pairs(&LiveMem(h), dict, max)
}

/// `Dictionary<int, T>` 的**候选布局暴力试**（探针用）：每个候选都拿「值对象是不是 `needle` 类」验，
/// 验过的那一套就是这一版运行时的布局。
///
/// 为什么值得这么写：`il2cpp.h` 那套在这台机器上对不上（ADR-0047 §4），而字典里装的正是
/// 「每位玩家的布阵 / 盟约」；只要定位对了，布阵就不必再靠形状扫（形状扫在实机上一份都没认出来）。
#[cfg(target_os = "windows")]
fn dump_dict_int_objects(
    h: w::Handle,
    dict: usize,
    needle: &str,
    label: &str,
    out: &mut String,
) {
    if dict < 0x1_0000 {
        out.push_str(&format!("      {label} 字典指针为空\n"));
        return;
    }
    let mut tried = 0u32;
    for cnt_off in [0x18usize, 0x20] {
        let Some(count) = w::rd_i32(h, dict + cnt_off) else { continue };
        if !(1..=32).contains(&count) {
            continue;
        }
        for ent_off in [0x10usize, 0x18, 0x20, 0x28, 0x30, 0x38, 0x40, 0x48] {
            if ent_off == cnt_off || ent_off == cnt_off + 4 {
                continue;
            }
            let Some(arr) = w::rd_u64(h, dict + ent_off) else { continue };
            if !(0x1_0000..0x8000_0000_0000).contains(&arr) {
                continue;
            }
            let Some(len) = w::rd_i32(h, arr as usize + 0x18) else { continue };
            if !(count..=4096).contains(&len) {
                continue;
            }
            for stride in [0x18usize, 0x20, 0x28] {
                tried += 1;
                let mut vals: Vec<(i32, u64)> = Vec::new();
                let mut ok = true;
                for i in 0..count as usize {
                    let e = arr as usize + 0x20 + i * stride;
                    let (Some(k), Some(v)) = (w::rd_i32(h, e + 8), w::rd_u64(h, e + 0x10))
                    else {
                        ok = false;
                        break;
                    };
                    if !(0..=64).contains(&k) || !(0x1_0000..0x8000_0000_0000).contains(&v) {
                        ok = false;
                        break;
                    }
                    let cls = w::rd_u64(h, v as usize).unwrap_or(0);
                    let name = w::class_name(h, cls).unwrap_or_default();
                    if !name.contains(needle) {
                        ok = false;
                        break;
                    }
                    vals.push((k, v));
                }
                if ok && vals.len() == count as usize {
                    out.push_str(&format!(
                        "      ✅ {label} 字典成立：count@{cnt_off:#x} · entries@{ent_off:#x} · 步长{stride:#x} → {count} 条\n"
                    ));
                    for (k, v) in vals {
                        if needle.contains("StaticScene") {
                            out.push_str(&format!("        [{k}] {}\n", dump_static_player(h, v as usize)));
                            let card = w::rd_u64(h, v as usize + 0x30).unwrap_or(0) as usize;
                            if card != 0 {
                                out.push_str(&format!("            playerCard@0x{card:X} :"));
                                for off in (0x10..=0x48).step_by(8) {
                                    out.push_str(&format!(" +{off:#x}=0x{:X}", w::rd_u64(h, card + off).unwrap_or(0)));
                                }
                                out.push_str("\n");
                                for (off, what) in [(0x10usize, "nickName"), (0x18, "nickNumber"), (0x40, "skin")] {
                                    let s = w::rd_u64(h, card + off).unwrap_or(0);
                                    out.push_str(&format!("            {what}@+{off:#x} = {:?}\n", read_str(h, s)));
                                }
                            }
                        } else {
                            out.push_str(&format!("        [{k}] @0x{v:X}\n", v = v));
                            out.push_str(&format!("            {}\n", dump_board(h, v as usize)));
                        }
                    }
                    return;
                }
            }
        }
    }
    out.push_str(&format!("      ❌ {label} 字典：{tried} 个候选布局都没验过，裸字如下：\n"));
    for off in [0x10usize, 0x18, 0x20, 0x28, 0x30, 0x38, 0x40, 0x48] {
        let p = w::rd_u64(h, dict + off).unwrap_or(0);
        let mut line = format!("        +{off:#x}=0x{p:X}");
        if (0x1_0000..0x8000_0000_0000).contains(&p) {
            let len = w::rd_i32(h, p as usize + 0x18);
            line.push_str(&format!("  arr.len@+0x18={len:?}"));
            let mut words = String::new();
            for q in 0..6usize {
                words.push_str(&format!(" 0x{:X}", w::rd_u64(h, p as usize + 0x20 + q * 8).unwrap_or(0)));
            }
            line.push_str(&format!("  data[0..6]:{words}"));
        }
        out.push_str(&line);
        out.push_str("\n");
    }
}

/// 候选的**类名分布**（诊断用）：认不出对象时，一眼能分出是「对象还没建」还是「类名不对」。
/// 只解前 8 个类名的串（每个类只读一次名字，不逐个对象解）。
#[cfg(target_os = "windows")]
fn dump_class_census(
    h: w::Handle,
    cands: &[(usize, u64)],
    label: &str,
    out: &mut String,
) {
    use std::collections::HashMap;
    let mut by_cls: HashMap<u64, usize> = HashMap::new();
    for (_, cls) in cands {
        *by_cls.entry(*cls).or_default() += 1;
    }
    let mut rows: Vec<(u64, usize)> = by_cls.into_iter().collect();
    rows.sort_by(|a, b| b.1.cmp(&a.1));
    out.push_str(&format!("   {label}候选类数 {}（前 8）：\n", rows.len()));
    for (cls, n) in rows.into_iter().take(8) {
        let name = w::class_name(h, cls).unwrap_or_default();
        out.push_str(&format!("      {n:>6}  {name}\n"));
    }
}


/// 从候选里挑「自战回合状态」：**按类名收口**（形状只能当初筛，ADR-0043 的教训），
/// 再要求「应出 ≥ 已杀 + 已漏」，多份取应出最大的那份（每局会留下上一局的旧对象）。
#[cfg(target_os = "windows")]
fn pick_self_battle(h: w::Handle, cands: Vec<(usize, u64)>) -> Option<(usize, u64)> {
    use std::collections::{HashMap, HashSet};
    let mut classes: HashMap<u64, Option<String>> = HashMap::new();
    let mut seen: HashSet<usize> = HashSet::new();
    let mut best: Option<(usize, u64, i32)> = None;
    for (va, cls) in cands {
        if !seen.insert(va) {
            continue;
        }
        let Some(name) = classes.entry(cls).or_insert_with(|| w::class_name(h, cls)) else {
            continue;
        };
        if !name.contains("SelfBattleRoundStatus") {
            continue;
        }
        let total = w::rd_i32(h, va + 0x10).unwrap_or(0);
        let killed = w::rd_i32(h, va + 0x30).unwrap_or(0);
        let escaped = w::rd_i32(h, va + 0x34).unwrap_or(0);
        if !(0..=3000).contains(&total) || killed + escaped > total.max(1) {
            continue;
        }
        let better = match best {
            None => true,
            Some((_, _, t0)) => total > t0,
        };
        if better {
            best = Some((va, cls, total));
        }
    }
    best.map(|(va, cls, _)| (va, cls))
}

/// 从候选里挑出真正的 `RunTimeScenePlayerData`：按类名筛，要求「序号互不相同、1..=4」。
#[cfg(target_os = "windows")]
fn pick_runtime_players(h: w::Handle, cands: Vec<(usize, u64)>) -> Vec<(usize, u64)> {
    use std::collections::{HashMap, HashSet};
    let mut classes: HashMap<u64, Option<String>> = HashMap::new();
    let mut by_cls: HashMap<u64, Vec<usize>> = HashMap::new();
    for (va, cls) in cands {
        let slot = by_cls.entry(cls).or_default();
        if slot.len() < 8 {
            slot.push(va);
        }
    }
    let mut best: Vec<(usize, u64)> = Vec::new();
    for (cls, vas) in &by_cls {
        let Some(name) = classes.entry(*cls).or_insert_with(|| w::class_name(h, *cls)) else {
            continue;
        };
        if name.as_str() != "RunTimeScenePlayerData" {
            continue;
        }
        let mut idx: HashSet<i32> = HashSet::new();
        let mut keep: Vec<(usize, u64)> = Vec::new();
        for &va in vas {
            let i = w::rd_i32(h, va + 0x10).unwrap_or(0);
            if (1..=4).contains(&i) && idx.insert(i) {
                keep.push((va, *cls));
            }
        }
        if keep.len() > best.len() {
            best = keep;
        }
    }
    best.sort_by_key(|(va, _)| w::rd_i32(h, *va + 0x10).unwrap_or(0));
    best
}

/// 扫一遍堆、同时收「玩家运行时」与「自战回合状态」的候选（**一遍**，不重复读 5 GB）。
///
/// ADR-0137 起这就是 `probes_in` 的一个薄壳：探针（`probe_dump`）只要这两类对象，
/// 传一个空的字符串集合 + 空的命中区间，让 `probes_in` 不必去算命中槽。
#[cfg(target_os = "windows")]
fn record_candidates(
    handle: w::Handle,
    scope: &[(usize, usize)],
    meta_lo: u64,
    meta_hi: u64,
) -> (Vec<(usize, u64)>, Vec<(usize, u64)>) {
    let empty = std::collections::HashSet::new();
    let mut acc = Probes::default();
    // `hit_lo > hit_hi` = 一个命中都不收（区间判据恒假），只走状态 / 记录板那两条形状判据
    for p in for_each_chunk(handle, scope, |h, part| {
        vec![probes_in(h, part, &empty, 1, 0, meta_lo, meta_hi, None, 0, 0, 0)]
    }) {
        acc.merge(p);
    }
    (acc.runtime, acc.selfb)
}

/// 记录本的累积器（活在点读循环里；换局就整个丢掉重建）。
/// 一回合某个玩家的存档格：`布阵 / 盟约 / 商店等级 / 生命首 / 生命末 / 掉血`。
///
/// 生命首末就是「这回合掉血多少」的近似（4 位玩家每拍都在 `status.players` 里，ADR-0043）；
/// 掉血以服务端那份按人按回合的表为准（`hp_lost`，见 `note_hp_cost`）—— 回合切换那一拍
/// 客户端已经把血扣掉了，只看首末会把掉血算到下一回合。
type RecRoundCell = (
    Vec<RecChess>,
    Vec<RecBond>,
    i32,
    Option<i32>,
    Option<i32>,
    Option<i32>,
);

/// 待观察的「一次装备使用 → 客户端金币第一次变化」（ADR-0225）。
///
/// 记录 `item_uses` 的下标（`index`）、使用前客户端 `shopCoin`（`before`）和已等拍数。
/// 首次看到 `shopCoin` 变化就写回这条 `RecItemUse.coin_after`；超时则保持未确认。
/// 不按道具挑（Rust 没有静态表）—— 前端只对驮兽储蓄罐显示 `+N 资金`。
#[cfg(target_os = "windows")]
#[derive(Clone, Debug)]
struct CoinGainProbe {
    index: usize,
    before: i32,
    ticks: u32,
}

/// 等多少拍（约 0.5 s/拍 → 10 s）还没有客户端金币变化就放弃确认。
const COIN_GAIN_TIMEOUT_TICKS: u32 = 20;

/// 当前这一段还没封口的战斗时钟（ADR-0244）。
///
/// 整局是同一个 `BattleController`，所以用「钟回落」而不是地址切段；`provisional`
/// = 这段是在刚进入战斗阶段时读到的、还没被一次回落证实 —— 第一次回落时丢掉。
#[cfg(target_os = "windows")]
#[derive(Clone, Copy, Debug)]
struct BattleClockSeg {
    bc: usize,
    round: i32,
    /// `m_realPlayTime`：真实秒（诊断用）
    real: f32,
    /// `s_fixedPlayTime`：游戏内秒（DPS 分母）；这一拍没读到就是 `None`
    game: Option<f32>,
    /// 入场待定段：第一次钟回落之前不往回合总时长里加
    provisional: bool,
}

#[cfg(target_os = "windows")]
#[derive(Default)]
struct RecBook {
    /// 这一局的「身份」（状态对象 + 场景对象地址）：变了就是换局
    key: u64,
    /// 这一局的 `stageSeed`（`SceneGameData.stage_seed`；0 = 还没读到）。
    ///
    /// 为什么地址之外还要 seed：**新一局可能复用上一局的对象地址**（同一块堆），
    /// 那时 `key` 不变，但这是两个不同的对局 —— 只按地址判会把上一局的 `saved_path` 带进新局，
    /// 于是 `poll` 一进来就看到 `saved.is_some()` → 立刻「结算收工」→ 错误关闭扫描
    /// （用户 2026-11-26：「自动关扫描功能经常读到旧数据，导致错误关闭」）。
    seed: i32,
    /// (回合, 玩家序号) → 那一回合**最后看到的**布阵 / 盟约 / 商店等级 / 生命首末
    rounds: std::collections::BTreeMap<(i32, i32), RecRoundCell>,
    /// **(回合, 玩家) → 这一回合的布阵已经按「进入战斗后的那一拍」锁定**（ADR-0117）。
    ///
    /// 锁定之后，备战 / 结算那几拍的布阵不再覆盖它 —— 备战阶段玩家本来就会挪棋子（正常操作），
    /// 换回合前后 `round` 可能还停在上一回合、读到的已是下一回合的调整中状态。
    board_locked: std::collections::BTreeSet<(i32, i32)>,
    /// (回合, 玩家序号) → 那一回合**最后看到的**「策略 / 指令」
    /// （策略被道具换掉、追随者们每回合换指令 —— 都是按回合记，导出时再压成变化点）
    bands: std::collections::BTreeMap<(i32, i32), (Option<String>, Option<String>)>,
    /// **上一局每个座位最后读到的指令**（只用来挡「换局开头那几拍读到的是上一局那条指令」）。
    ///
    /// 用户 2026-12-14 23:5x：「追随者们前三回合的策略为什么遗漏了」—— 原来挡脏数据用的是
    /// 「开局 120 s 内不记 `skill`」，可 R1/R2 整个都落在这 120 s 里，追随者们（`band_random`）
    /// 每回合换的指令就永远少前两三条。现在只挡**和上一局最后那条相同**的读数，其余照记。
    prev_skill: std::collections::BTreeMap<i32, String>,
    /// 漏怪流水：**同一只怪（`enemyInstId`）只记一次**，值 = 第一次读到它的那一回合。
    ///
    /// 键里**不带回合**：客户端那份 `HelpBattleData.escapedEnemyInfos` 与服务端
    /// `helpBattleInfo.escapedEnemies` 都是**整场联防的累计列表**，同一只怪后面每一拍都会再读到；
    /// 带回合就会同一只怪按回合各记一条（用户 2026-11-30：「漏怪数记录不对」）。
    escapes: std::collections::BTreeMap<(i32, i32, bool, String), i32>,
    /// **(回合, 归属玩家, 敌人 id) → 只数**：悬赏归属流水（最后拍到的那一拍为准）
    bounties: std::collections::BTreeMap<(i32, i32, String), i32>,
    /// **(回合, 玩家序号) → (选中卡 id, 槽位)**：谁在悬赏档里选了第几张（**直接**读出来的，
    /// 不是靠 `effectEnemies` 反推 —— 纯增益类悬赏只有这条能记到）
    picks: std::collections::BTreeMap<(i32, i32), (String, i32)>,
    /// **(回合, 玩家, 棋子 id) → 对领袖伤害**：首领回合的干员输出（ADR-0116）。
    ///
    /// 同一回合内 `damage` 只增不减，取**最大值**（结算前最后一拍可能已经清表）。
    boss_damage: std::collections::BTreeMap<i32, Vec<(i32, i32, i64)>>,
    /// **回合 → 那份榜单属于哪一场战斗**（`BossBattleData.bossHp`，这场首领的总生命）。
    ///
    /// 换战斗时它会变（2026-12-10：R14 = 26,285,550 → R15 = 32,372,730，战斗期间恒定），
    /// 所以拿它当「同一场」的判据（ADR-0147）。以前只看「总量只增不减」，于是 R14 收尾那几拍
    /// （回合号已经翻到 15、客户端还没清表）冒充成了 R15 的榜；R15 真榜总量更小，永远顶不掉，
    /// 两回合就显示成同一张榜。
    boss_damage_hp: std::collections::BTreeMap<i32, i32>,
    /// **回合 → 领袖总生命**（本回合见到的 `BossBattleData.bossHp` 最大值；百分比的分母）
    boss_hp: std::collections::BTreeMap<i32, i32>,
    /// **回合 → 领袖血条最低剩余比例**（`BossBattleRoundStatus.bossHpRatio`，0~1；
    /// 只收读到过的最小值，ADR-0223）
    boss_hp_ratio: std::collections::BTreeMap<i32, f32>,
    /// **(回合, 玩家) → 服务端统计的对领袖伤害**（`LivePlayer.bossDamage`，只增取最大；
    /// ADR-0223）
    boss_server_damage: std::collections::BTreeMap<(i32, i32), i64>,
    /// **回合 → (玩家, 棋子实例) → (对领袖伤害, 命中数, 单次最高)**：上行 `341` 的累加（ADR-0204 §17）。
    ///
    /// 同一回合内只增，取最大值。
    boss_hits:
        std::collections::BTreeMap<i32, std::collections::BTreeMap<(i32, i32), (i64, i64, i32)>>,
    /// **(回合, 玩家) → (占领袖比例, 伤害)**：每位玩家的总伤害（只增，取最大）
    boss_players: std::collections::BTreeMap<(i32, i32), (f64, i64)>,
    /// **回合 → [(干员, 目标) → 伤害]**：逐事件聚合（`BattleLogger.m_logs`，ADR-0116 §6）。
    ///
    /// 每拍整份替换（同一场战斗里只增），不跨回合合并。
    damage_pairs: std::collections::BTreeMap<i32, std::collections::BTreeMap<(String, String), f64>>,
    /// **回合 → 干员 → (总输出, 按伤害类型分桶, 单次最高, 其中召唤物/装置)**（`BattleStats.charAdvancedStats`，
    /// ADR-0116 §6 / ADR-0136 / ADR-0146 / ADR-0203）。
    ///
    /// 同一回合内只增（这一格是累计值）；换战斗后客户端会清表，所以「取最大值」而不是「整份替换」：
    /// 结算那一拍读到的常常已经是空的。分桶与单次最高跟总输出**同一行**记，取最大值时一起换 ——
    /// 不会出现「总数是 A 拍的、分桶是 B 拍的」那种拼不上的组合。
    char_output: std::collections::BTreeMap<
        i32,
        std::collections::BTreeMap<String, (f64, Vec<f32>, f64, f64)>,
    >,
    /// **联防逐杀**（ADR-0218）：回合 → 玩家 → 实际兜掉的只数（`killedByPlayer`）。
    help_kills: std::collections::BTreeMap<i32, std::collections::BTreeMap<i32, i32>>,
    /// **联防中再次漏掉**（`369`）：回合 → 只数。
    help_escaped: std::collections::BTreeMap<i32, i32>,
    /// **这场联防的漏怪池总数**（`enemyCntInTotal`）：回合 → 只数。
    help_pool: std::collections::BTreeMap<i32, i32>,
    /// 见过 `state=5` 的回合（保证这一回合有一条兜的数据，哪怕没杀也没漏）。
    help_rounds: std::collections::BTreeSet<i32>,
    /// 最近一场联防的回合（`369` 归到哪一回合）。
    last_help_round: Option<i32>,
    /// 正在读的这一场联防：`(回合, killInfos 已读到第几条)`。
    help_active: Option<(i32, usize)>,
    /// 已计入的联防击杀（按敌人实例去重；上一场的残留不会重记）。
    help_kill_seen: std::collections::BTreeSet<(i32, i32, i32, i32)>,
    /// **回合 → 自战漏掉的只数**（老采集端没有 `337` 正文时只有这个数，拿计数增量填）。
    /// 用户 2026-11-30：「我要的是自己漏的怪的」—— 联防那份不含自己作战漏的。
    self_leaks: std::collections::BTreeMap<i32, i32>,
    /// **回合 → 自己作战漏掉的每一只**（`337` 正文的 `enemyInstId` + 反查到的敌人 id）。
    ///
    /// 键是 `inst`（正文没解出来时用 `-ms` 保证每条都不同），值带敌人 id ——
    /// 敌人 id 允许晚一拍补（`selfBattleInfo` 那一拍还没读到也能先记数量，见
    /// `resolve_self_escapes`）。
    self_escapes: std::collections::BTreeMap<i32, std::collections::BTreeMap<i64, RecSelfEscape>>,
    /// **自己作战漏掉的实例 id 全集**（`337` 的 `enemyInstId`，整局只增）。
    ///
    /// 联防列表里「召唤物条目」没有敌人名字、也认不出归属（`owner=0`），但它的实例 id
    /// 跟 `337` 同一套 —— 拿这张集合一查就知道「这只是自己漏的」，可以补归属。
    self_escape_insts: std::collections::BTreeSet<i32>,
    /// **实例 id → 敌人 id 的整场反查表**：来源是联防流水条目自己带的那一对
    /// （`AutoChessBattleEscapedEnemyInfo.enemyInstId` + `enemyId`）。
    ///
    /// 为什么可以跨回合：实例号是**整场唯一**的（召唤物是 32 位编码，`召唤者<<16 | 序号<<8 | 1`），
    /// 所以同一只怪在第几回合读到都指同一只。以前不敢跨回合是因为实例号被截断成低 16 位、
    /// 截断值会在不同回合撞车（见 `pick_self_inst`）。
    ///
    /// 仍然留一道保险：同一个 `(实例, 召唤标记)` 在不同回合对上**不同**敌人时进
    /// `inst_enemy_bad`，之后不再用它 —— 宁可没有名字，也不安错名字。
    inst_enemy_seen: std::collections::BTreeMap<(i32, bool), String>,
    /// 对不上的 `(实例, 召唤标记)`（见上）。
    inst_enemy_bad: std::collections::BTreeSet<(i32, bool)>,
    /// 每位玩家**上一拍**的 `(回合, 生命)`：用来把「回合切换那一拍才看到的掉血」算回上一回合。
    last_hp: std::collections::BTreeMap<i32, (i32, i32)>,
    /// **掉线**的玩家：uid → 第一次看到「离线」的回合（重连就删掉）。
    ///
    /// 掉线的人在内存里往往还留着一条（托管继续），不分这一格的话界面上跟活人一样。
    offline_since: std::collections::BTreeMap<i32, i32>,
    /// 每位玩家的最新一拍（生命 / 金币 / 商店等级 / 上限 / 当前布阵）
    players: std::collections::BTreeMap<i32, RecBoard>,
    /// **本机玩家把道具装到干员身上的流水**（上行 323，ADR-0225；按回合升序）
    item_uses: Vec<RecItemUse>,
    /// 已经记过的商店刷新键 `(回合, refreshSeq)`（ADR-0232；同键重复的 306/354 不重复记）
    shop_refresh_seen: std::collections::BTreeSet<(i32, i32)>,
    /// **每次商店刷新的整版货物**（306 / 354 的 `store`，ADR-0232）
    shop_refreshes: Vec<RecShopRefresh>,
    /// **本机玩家的成功买入**（317 + 354，ADR-0232）
    shop_buys: Vec<RecShopBuy>,
    /// **本机玩家的干员卖出**（325 且 `chessType == CHAR`，ADR-0232）
    shop_sells: Vec<RecShopSell>,
    /// **(玩家序号, 实例 id) → 棋子 id**：本局每拍读到的所有棋子（跨拍保留 ——
    /// 消耗型道具离手之后，323 才到、或者下一拍才取到事件，还要靠这张表把实例对回 id）
    inst_chess: std::collections::BTreeMap<(i32, i32), String>,
    /// 金币记录（ADR-0225）：待观察的装备使用（等客户端 `shopCoin` 第一次变化，写回 `coin_after`）
    coin_probes: Vec<CoinGainProbe>,
    /// 昵称与策略（`StaticScenePlayerData`，**昵称**整局不变；策略可能被换，见 `bands`）
    names: std::collections::BTreeMap<i32, (Option<String>, Option<String>)>,
    /// 抓包 `300` 给的那份策略（每人一份，**整局不变** —— 它是开局策略）。
    /// 存它是为了「抓包没变就别覆盖内存」：内存那份如果读到策略被换掉，不能被开局的旧值盖回去。
    net_bands: std::collections::BTreeMap<i32, String>,
    /// 见过的最小 / 最大回合（用来判断「回合倒退 = 换局」）
    max_round: i32,
    /// 这一局什么时候开始的（第一拍给它记时间；ADR-0050）
    started_at: i64,
    /// 进结算 / 结束那一刻的时间（0 = 还没结束）
    ended_at: i64,
    /// **最后一次读到的场景数据**：结算那几拍 `SceneGameData` 常常已经没了，
    /// 落盘时用它兜底（否则 JSON 里 `scene` 是 `null`、文件名后缀是 `-0`）。
    last_scene: Option<LiveScene>,
    /// 结算那份 JSON 的路径（一局只写一次）
    saved_path: Option<String>,
    /// **正在落盘的认领号**（ADR-0214）：锁外读称号 / 写文件期间，防止同一局另一拍重复写。
    ///
    /// `None` = 没人在写；换局时随 `RecBook` 一起重置。
    save_claim: Option<u64>,
    /// **回合 → 已经结束的几段战斗之和 + 当前这一段**（秒；`m_realPlayTime`，ADR-0160 / 0244）。
    /// 只在战斗阶段（4 / 5 / 6）累计，离开战斗阶段就封口（ADR-0244）。
    battle_secs: std::collections::BTreeMap<i32, f32>,
    /// 已经写过 `[battle] R<n> 结束` 的回合（同上，写最终时钟）。
    battle_done: std::collections::BTreeSet<i32>,
    /// **还没封口的那一段战斗**（ADR-0244）：`bc / 回合 / 真实钟 / 游戏钟 / 是否入场待定`。
    ///
    /// 同一场比赛里 `BattleController` 会被整个复用，地址不再能区分每段战斗；
    /// 真正切段的信号是「钟回落到接近 0」。入场第一段可能是备战带出来的尾巴，
    /// 所以先记成待定（provisional），第一次回落时整段丢掉；之后同一回合里的回落
    /// （例如联防）才累加（ADR-0162 / 0163 / 0244）。
    battle_seg: Option<BattleClockSeg>,
    /// **回合 → 已经结束的那几段战斗之和**（同一回合多段时累加）。
    battle_base: std::collections::BTreeMap<i32, f32>,
    /// **回合 → 游戏内战斗时长**（秒，`s_fixedPlayTime`，ADR-0163）。
    game_secs: std::collections::BTreeMap<i32, f32>,
    /// 回合 → 已经结束的那几段游戏钟之和。
    game_base: std::collections::BTreeMap<i32, f32>,
    /// **由对局结束状态推断的奖杯数**（`settlement::trophy_from_settle`，PRTS 奖杯表；ADR-0206）。
    ///
    /// 奖杯数不再读内存（赛季总奖杯差值那条路已经删掉，ADR-0206）—— 结算那拍按 `settle`
    /// 的结论 + 难度查表，写进 `records.trophy`；老存档 `null` 的在读取时补。
    trophy: Option<i32>,
    /// **本局怎么结束的**（ADR-0174）：结算那一拍读到的 `settleState` + 逐首领死活。
    settle: Option<RecSettle>,
}

#[cfg(target_os = "windows")]
impl RecBook {
    /// 把一个玩家的静态资料（昵称 / 策略）记下来。
    ///
    /// **只补非空**：这一拍读不到（进对局后 `static_players` 常为空 / 昵称读成 `None`）时
    /// 不能把已经知道的值抹掉 —— 尤其策略：抹掉就再也填不回来（抓包那份「没变就不覆盖」）。
    fn set_static(&mut self, addrs: &[(usize, u64)], h: w::Handle) {
        for (index, name, band) in read_static_players(h, addrs) {
            let e = self.names.entry(index).or_insert((None, None));
            if name.is_some() {
                e.0 = name;
            }
            // **策略以抓包为准**：`net_bands` 里已经有这一位（`300` 给过初始策略）时，内存那份
            // 一律不许覆盖 —— 进对局头几拍那 4 份 `StaticScenePlayerData` 还是**上一局**的，
            // 盖上去就成了「开局策略是上一局那条、开局血也跟着错」（2026-11-30 09:35 那局：
            // 追随者们被记成 R1/R2 的 `band_mech`）。昵称不受影响，照旧以内存兜底。
            if band.is_some() && !self.net_bands.contains_key(&index) {
                e.1 = band;
            }
        }
    }

    /// **吸收这一拍读到的联防数据**（ADR-0218）。
    ///
    /// - `state=5` 才算联防；`help_rounds` 记下这一回合，保证记录里有一行（哪怕没杀也没漏）；
    /// - 只从 `killInfos` **被 Reset 清空**（长度 0）时开始认这一场 —— 上一场的列表会残留到
    ///   新回合，按长度从 0 开始读，旧条目就不会被当成这一场的击杀；
    /// - 离开 `state=5` 后再补读一次列表尾部（最后几只可能落在阶段切换那一拍）；
    /// - `help_pool` 取这一场见过的最大的 `enemyCntInTotal`（池子只填一次，先到 0 后到位）。
    #[cfg(target_os = "windows")]
    fn absorb_help(&mut self, h: w::Handle, center: usize, round: i32, state: i32) {
        let Some(help_st) = help_battle_status_of(h, center) else {
            if state != 5 {
                self.help_active = None;
            }
            return;
        };
        let len = help_kill_list_len(h, help_st);
        if state == 5 && (1..=15).contains(&round) {
            self.help_rounds.insert(round);
            self.last_help_round = Some(round);
            if self.help_active.map(|(r, _)| r) != Some(round) {
                // 上一场的半截不能再往新回合里读；等这一场的列表被 Reset 清空再开始。
                self.help_active = None;
                if len == 0 {
                    self.help_active = Some((round, 0));
                }
            }
        }
        if let Some((active_round, mut seen)) = self.help_active {
            if len < seen {
                seen = 0;
            }
            if state == 5 {
                let pool = w::rd_i32(h, help_st + 0x10).unwrap_or(0).max(0);
                let slot = self.help_pool.entry(active_round).or_insert(0);
                if pool > *slot {
                    *slot = pool;
                }
            }
            if len > seen {
                let new = read_help_kills(h, help_st, seen, len);
                for (i, k) in (seen..len).zip(new.into_iter()) {
                    if !self.help_kill_seen.insert(help_kill_key(i, &k)) {
                        continue;
                    }
                    if (1..=4).contains(&k.killed_by_player) {
                        *self
                            .help_kills
                            .entry(active_round)
                            .or_default()
                            .entry(k.killed_by_player)
                            .or_insert(0) += 1;
                    }
                }
                seen = len;
            }
            self.help_active = if state == 5 { Some((active_round, seen)) } else { None };
        }
    }

    /// 抓包给的 4 人名单**（`300.staticPlayers`：昵称 + 策略）—— 覆盖内存那份。
    ///
    /// 用户 2026-11-28：「抓包可以得到玩家的策略和昵称，进入对局后，对局记录没显示玩家昵称，
    /// 策略有时也读不到，这部分以抓包为准更好。」内存那 4 份 `StaticScenePlayerData` 进对局后
    /// 会消失（`static_players` 为空），而 `300` 里的这份整局都在。
    ///
    /// `round` 只用来给「初始策略」定时间线起点（`300` 在载入阶段就到了，那时就是 R1）。
    fn apply_net_players(&mut self, players: &[crate::netsniff::NetPlayer], round: i32) {
        // 昵称：抓包整局都在，直接覆盖（内存那份进对局后常消失）
        for p in players {
            if p.index <= 0 {
                continue;
            }
            if !p.nick.is_empty() {
                self.names.entry(p.index).or_insert((None, None)).0 = Some(p.nick.clone());
            }
        }
        // 策略：**只在抓包这一份变了的时候才覆盖**。
        // 抓包给的是开局策略（整局同一条）；内存那份可能读到「被道具换掉」的策略，
        // 每拍都拿开局值盖回去就永远看不到变化（用户 2026-11-28）。
        for p in players {
            if p.index <= 0 || p.band_id.is_empty() {
                continue;
            }
            let prev = self.net_bands.get(&p.index);
            if prev == Some(&p.band_id) {
                continue; // 抓包没变 → 内存读到的变化保留
            }
            self.net_bands.insert(p.index, p.band_id.clone());
            self.names.entry(p.index).or_insert((None, None)).1 = Some(p.band_id.clone());
        }
        // 初始策略 = 时间线的第一条（只补空，不覆盖后面拍到的变化）
        let r = if (1..=15).contains(&round) { round } else { 1 };
        for p in players {
            if p.index <= 0 || p.band_id.is_empty() {
                continue;
            }
            let slot = self.bands.entry((r, p.index)).or_default();
            if slot.0.is_none() {
                slot.0 = Some(p.band_id.clone());
            }
        }
    }

    /// 吃下一拍：当前回合 + 4 位玩家的现场 + 这一拍的漏怪明细。
    ///
    /// 返回**这一拍新记到的**漏怪（已经去重过的），调用方拿去写 `[leaks]` 日志 —— 下次实机
    /// 就能对着游戏核「漏了几只 / 谁漏的」，不用再让用户点任何东西。
    ///
    /// `in_match` = 这一拍**确实在对局阶段**（`state ∈ 2..=6 / 100..=104`）。结算 / 结束那几拍
    /// 只记布阵与漏怪、**不记策略** —— 客户端会重建 / 复用对象，`skillStatus.skillId` 可能指到
    /// 别人的那条（2026-11-28 23:13 那局 P1 整局都是「复奏」，却在 R15 结算那一拍记成「卡莱莎」）。
    fn absorb(
        &mut self,
        round: i32,
        boards: Vec<RecBoard>,
        escapes: Vec<RecEscape>,
        in_match: bool,
        self_index: i32,
    ) -> Vec<RecEscape> {
        // 测试 / 老调用方没有阶段信息：按「没在战斗」处理（布阵不做战斗锁定）
        self.absorb_at(round, boards, escapes, in_match, self_index, 0)
    }

    /// 记「这一回合实际打了多久」（ADR-0160 / 0162 / 0163 / 0244）。
    ///
    /// **只在战斗阶段（4 作战 / 5 联防 / 6 首领战）累计**；一离开战斗阶段就把当前段封口
    /// （`close_battle_seg`），备战 / 结算期间游戏钟再怎么涨都不再写进来 —— 2026-12-27 04:30
    /// 那局 R14 只打了约 28 s，R15 备战 3.5 min 里钟涨到 208 s，旧实现把这截算进了 R14。
    ///
    /// 同一把 `BattleController` 整局复用，切段靠**钟回落**而不是地址：
    /// 刚进入战斗阶段的第一段可能是备战带出来的尾巴（`provisional`），第一次回落时整段丢掉；
    /// 之后的回落（同一回合多段战斗，例如联防）把上一段加进 `*_base`，新一段接上。
    ///
    /// 返回 `true` = 开了新的一段（调用方写一行 `[battle]` 诊断）。
    fn absorb_phase(
        &mut self,
        round: i32,
        state: i32,
        clock: Option<(usize, f32, Option<f32>)>,
    ) -> bool {
        if !matches!(state, 4 | 5 | 6) || !(1..=15).contains(&round) {
            // 离开战斗阶段 = 这一场结束：封口，之后备战 / 结算里的钟涨爱涨多久都不算
            self.close_battle_seg();
            return false;
        }
        let Some((bc, t, g)) = clock else { return false };
        if !t.is_finite() || t < 0.0 {
            return false;
        }
        let g = g.filter(|v| v.is_finite() && *v >= 0.0);

        if let Some(seg) = self.battle_seg {
            if seg.bc == bc && seg.round == round {
                // 确认过的段只认「两个钟都明显回落」（游戏钟先掉、实时钟晚一拍的那一拍照常取 max）。
                // 入场待定段还认「回到开打附近」：回落后下一拍可能因为扫描慢了半拍落在 1~3 s。
                let fresh = t < 3.0 && g.map_or(true, |v| v < 6.0);
                let both_drop = t + 0.5 < seg.real
                    && match (seg.game, g) {
                        (Some(last), Some(now)) => now + 0.5 < last,
                        _ => true,
                    };
                // 确认过的段不认 fresh（刚回落后 t 还小，连续几拍都 < 3 s 会把同一段反复切开）
                let reset = both_drop || (seg.provisional && fresh);
                if reset {
                    // 入场待定段（多半是上一场 / 备战带出来的钟）整段丢掉；
                    // 已经确认过的段（例如主战斗之后的联防）累加。
                    if !seg.provisional {
                        *self.battle_base.entry(round).or_insert(0.0) += seg.real;
                        if let Some(gv) = seg.game {
                            *self.game_base.entry(round).or_insert(0.0) += gv;
                        }
                    }
                    self.battle_seg = Some(BattleClockSeg {
                        bc,
                        round,
                        real: t,
                        game: g,
                        provisional: false,
                    });
                    let rb = self.battle_base.get(&round).copied().unwrap_or(0.0);
                    self.battle_secs.insert(round, rb + t);
                    let gb = self.game_base.get(&round).copied().unwrap_or(0.0);
                    if let Some(gv) = g {
                        self.game_secs.insert(round, gb + gv);
                    } else if gb > 0.0 {
                        self.game_secs.insert(round, gb);
                    } else {
                        self.game_secs.remove(&round);
                    }
                    return true;
                }
                // 同一段：各自取最大（游戏钟可能先掉到 0，但实时钟还在旧值 ——
                // 这一拍不能把旧游戏钟冲掉，等两钟都回落才切段）。
                let real = seg.real.max(t);
                let game = match (seg.game, g) {
                    (Some(a), Some(b)) => Some(a.max(b)),
                    (Some(a), None) => Some(a),
                    (None, Some(b)) => Some(b),
                    (None, None) => None,
                };
                self.battle_seg = Some(BattleClockSeg { real, game, ..seg });
                let rb = self.battle_base.get(&round).copied().unwrap_or(0.0);
                self.battle_secs.insert(round, rb + real);
                if let Some(gv) = game {
                    let gb = self.game_base.get(&round).copied().unwrap_or(0.0);
                    self.game_secs.insert(round, gb + gv);
                }
                return false;
            }
            // 换回合 / 换战斗实例：旧段先封口（不再追加），新一段从头记
            self.close_battle_seg();
        }

        // 新开一段。刚进战斗阶段时读到的钟可能是备战带出来的：先当待定段，
        // 等第一次回落再丢；如果整场都没回落（HUD 中途接上），封口时照样算它。
        let provisional = !(t < 3.0 && g.map_or(true, |v| v < 6.0));
        self.battle_seg = Some(BattleClockSeg { bc, round, real: t, game: g, provisional });
        let rb = self.battle_base.get(&round).copied().unwrap_or(0.0);
        self.battle_secs.insert(round, rb + t);
        if let Some(gv) = g {
            let gb = self.game_base.get(&round).copied().unwrap_or(0.0);
            self.game_secs.insert(round, gb + gv);
        }
        true
    }

    /// 把当前还没封口的战斗段计入它所属回合，然后清空当前段（ADR-0244）。
    ///
    /// 只在**离开战斗阶段**或**换回合 / 换实例**时调。待定段也计入（HUD 中途接上时
    /// 可能整场都等不到一次回落）；「待定段丢掉」只发生在同一段里的第一次回落。
    fn close_battle_seg(&mut self) {
        let Some(seg) = self.battle_seg.take() else { return };
        *self.battle_base.entry(seg.round).or_insert(0.0) += seg.real;
        let rb = self.battle_base.get(&seg.round).copied().unwrap_or(0.0);
        self.battle_secs.insert(seg.round, rb);
        if let Some(gv) = seg.game {
            *self.game_base.entry(seg.round).or_insert(0.0) += gv;
            let gb = self.game_base.get(&seg.round).copied().unwrap_or(0.0);
            self.game_secs.insert(seg.round, gb);
        } else {
            let gb = self.game_base.get(&seg.round).copied().unwrap_or(0.0);
            if gb > 0.0 {
                self.game_secs.insert(seg.round, gb);
            }
        }
    }

    /// `(玩家序号, 实例 id)` → 棋子 id。自己序号已知就只看自己那行；未知时全表找、**唯一才用**
    /// （实例号可能碰巧撞上别人的；拿不准就返回 `None`，不编一个道具 id 出来）。
    fn chess_of_inst(&self, self_index: i32, inst: i32) -> Option<String> {
        if inst <= 0 {
            return None;
        }
        if self_index > 0 {
            return self.inst_chess.get(&(self_index, inst)).cloned();
        }
        let mut found: Option<&String> = None;
        for ((_, i), id) in &self.inst_chess {
            if *i != inst {
                continue;
            }
            match found {
                None => found = Some(id),
                Some(prev) if prev != id => return None,
                _ => {}
            }
        }
        found.cloned()
    }

    /// 把这一拍取到的 323 事件落成 `RecItemUse`：道具 / 目标干员都用 `(自己, 实例)` 表解析。
    ///
    /// 回合号没读到（≤ 0）就**不记**：没有回合的流水放进「按回合看」的详情里只能瞎排；
    /// 道具实例解析不到的也不记 —— 不拿实例号冒充棋子 id。
    fn absorb_item_uses(
        &mut self,
        round: i32,
        self_index: i32,
        events: Vec<crate::netsniff::ItemUseEvent>,
    ) {
        if !(1..=15).contains(&round) {
            return;
        }
        for ev in events {
            let Some(item) = self.chess_of_inst(self_index, ev.equip_inst) else {
                continue;
            };
            if item.is_empty() {
                continue;
            }
            let target = self.chess_of_inst(self_index, ev.char_inst).unwrap_or_default();
            self.item_uses.push(RecItemUse {
                round,
                item,
                target,
                item_inst: ev.equip_inst,
                target_inst: ev.char_inst,
                coin_before: None,
                coin_after: None,
            });
        }
    }

    /// 把这一拍取到的商店事件落进 `Records.shop*`（ADR-0232）。
    ///
    /// 刷新按 `(round, refreshSeq)` 去重：同一刷新后续的 354 / 306 只更新抓包侧的当前货物，
    /// 不再往这里塞第二条。回合号是事件自带的（来自那一帧的 PreparationStatus），
    /// 不依赖这一拍内存回合号 —— 换回合那几拍也不会归错。
    fn absorb_shop_events(&mut self, events: crate::netsniff::ShopEvents) {
        for r in events.refreshes {
            if !(1..=15).contains(&r.round) || !self.shop_refresh_seen.insert((r.round, r.seq)) {
                continue;
            }
            self.shop_refreshes.push(RecShopRefresh {
                round: r.round,
                seq: r.seq,
                level: r.level,
                coin: r.coin,
                upgrade_price: r.upgrade_price,
                refresh_price: r.refresh_price,
                goods_type: r.goods_type,
                free_refresh_cnt: r.free_refresh_cnt,
                special_refresh: r.special_refresh,
                goods: r
                    .goods
                    .into_iter()
                    .map(|g| RecShopGood {
                        slot: g.slot,
                        chess: g.chess,
                        price: g.price,
                        frozen: g.frozen,
                    })
                    .collect(),
            });
        }
        for b in events.buys {
            if !(1..=15).contains(&b.round) {
                continue;
            }
            self.shop_buys.push(RecShopBuy {
                round: b.round,
                seq: b.seq,
                slot: b.slot,
                is_special: b.is_special,
                chess: b.chess,
                price: b.price,
            });
        }
        for s in events.sells {
            if !(1..=15).contains(&s.round) {
                continue;
            }
            self.shop_sells.push(RecShopSell {
                round: s.round,
                seq: s.seq,
                inst: s.inst,
                chess: s.chess,
                price: s.price,
            });
        }
    }

    /// 给一条 `item_uses` 准备金币记录（ADR-0225）：`before` 是使用前那一拍读到的客户端金币，
    /// `cur` 是这一拍；当前已经变了就写 `coin_after`，否则挂起等下一次变化（超时放弃）。
    ///
    /// 只在「这一拍恰好新增 1 条 323」时调用（同拍多条不分摊金币）。
    fn start_coin_probe(&mut self, index: usize, before: Option<i32>, cur: Option<i32>) {
        let Some(before) = before else { return };
        let Some(row) = self.item_uses.get_mut(index) else { return };
        row.coin_before = Some(before);
        if let Some(c) = cur {
            if c != before {
                row.coin_after = Some(c);
                return;
            }
        }
        self.coin_probes.push(CoinGainProbe { index, before, ticks: 0 });
    }

    /// 每拍看挂起的金币记录：客户端 `shopCoin` 第一次变化就写回 `coin_after`；换回合或超时放弃。
    fn poll_coin_probes(&mut self, round: i32, cur: Option<i32>) {
        let mut keep = Vec::new();
        for mut p in self.coin_probes.drain(..) {
            p.ticks = p.ticks.saturating_add(1);
            let Some(row) = self.item_uses.get(p.index) else { continue };
            if round > 0 && row.round != round {
                continue;
            }
            if let Some(c) = cur {
                if c != p.before {
                    if let Some(row) = self.item_uses.get_mut(p.index) {
                        row.coin_after = Some(c);
                    }
                    continue;
                }
            }
            if p.ticks < COIN_GAIN_TIMEOUT_TICKS {
                keep.push(p);
            }
        }
        self.coin_probes = keep;
    }

    fn absorb_at(
        &mut self,
        round: i32,
        mut boards: Vec<RecBoard>,
        escapes: Vec<RecEscape>,
        in_match: bool,
        self_index: i32,
        state: i32,
    ) -> Vec<RecEscape> {
        // 回合倒退 = 换了一局（同一局里回合只会往前走）→ 只留下这一拍。
        // ⚠️ 但 `round == 0` 只是**这一拍没读到回合**（链上对象短暂消失 / 结算清屏），
        // 不是「倒退回 R0」—— 2026-11-27 实机 R15 那几拍就是这样把 15 回合的记录清光的。
        if round > 0 && round < self.max_round {
            let key = self.key;
            let seed = self.seed;
            *self = RecBook { key, seed, ..Default::default() };
            // 换局：上一局还没取走的 323 不许带进新一局
            crate::netsniff::clear_item_uses();
            // 同理，上一局没取走的商店事件也不许混进新一局
            crate::netsniff::clear_shop_events();
        }
        if round > self.max_round {
            self.max_round = round;
        }
        for b in boards.iter_mut() {
            if let Some((name, band)) = self.names.get(&b.index) {
                b.name = name.clone();
                b.band = band.clone();
            }
        }
        // **实例 → 棋子 id 表**（跨拍保留，ADR-0225）：消耗型道具用完就从布阵里消失，
        // 323 事件到记录本这一拍再解时，道具实例只能从这张表对回 id。只收有效实例（> 0）。
        for b in &boards {
            for c in &b.chess {
                if c.inst > 0 && !c.id.is_empty() {
                    self.inst_chess.insert((b.index, c.inst), c.id.clone());
                }
            }
        }
        // 本机玩家这一拍收到的 323 事件（抓包线程写进队列）：按当前回合落成 itemUses。
        // 回合号这一拍没读到（≤ 0）→ 事件直接丢弃，不留在队列里等下一拍错位。
        // 金币记录（ADR-0225）：使用前 = 自身上一拍（self.players 还没换这一拍），
        // 当前 = 这一拍的 boards；只记客户端 `shopCoin`（服务端内存 store.coin 不跟手，不采用）。
        let prev_coin = self.players.get(&self_index).and_then(|b| b.coin);
        let cur_coin = boards
            .iter()
            .find(|b| b.index == self_index)
            .and_then(|b| b.coin);
        let first_new = self.item_uses.len();
        let uses = crate::netsniff::take_item_uses();
        self.absorb_item_uses(round, self_index, uses);
        // 商店事件（ADR-0232）：自带回合号，不走上面那个 `round`；每拍照取。
        let shop_events = crate::netsniff::take_shop_events();
        self.absorb_shop_events(shop_events);
        if self_index > 0 {
            self.poll_coin_probes(round, cur_coin);
            // 同拍新增恰好 1 条 → 金币变化才归它；0 条 / 多条都不分摊，留未确认
            if self.item_uses.len() == first_new + 1 {
                self.start_coin_probe(first_new, prev_coin, cur_coin);
            }
        }
        // **策略 / 指令按回合记**（用户 2026-11-28）：策略会被道具换掉、追随者们每回合换，
        // 都不是整局常量。只写读到的那一格（没读到就沿用这一回合上一次读到的值）。
        if in_match && (1..=15).contains(&round) {
            for b in &boards {
                if b.index <= 0 || (b.band.is_none() && b.skill.is_none()) {
                    continue;
                }
                let slot = self.bands.entry((round, b.index)).or_default();
                if b.band.is_some() {
                    slot.0 = b.band.clone();
                }
                // **只挡「还是上一局那条指令」**（2026-12-14 23:5x）：换局开头客户端 `skillStatus`
                // 还是上一局的（2026-11-30 09:35 那局 R1/R2 被记成上一局的策略），原来用
                // 「开局 120 s 内一律不记 `skill`」挡 —— 可 R1/R2 整个都在 120 s 里，
                // 追随者们（每回合换指令）的前两回合就永远记不到。现在改成按**值**判：
                // 开局 120 s 内、且读到的值和上一局该座位最后那条相同 → 当脏的跳过；其余照记。
                let early = self.started_at != 0 && now_secs() - self.started_at <= 120;
                let stale_skill = early
                    && b.skill.is_some()
                    && self.prev_skill.get(&b.index) == b.skill.as_ref();
                if b.skill.is_some() && !stale_skill {
                    slot.1 = b.skill.clone();
                }
            }
        }
        for b in boards {
            if b.index <= 0 {
                continue;
            }
            // **掉线状态先更新**：下面据此决定「这份冻结的旧数据要不要写进新回合」。
            //
            // 用户 2026-12-01：「掉线后生命还在变吗？」—— 实测**不再变**：那一局 P2 第 9 回合
            // 退了以后生命一直是 15、布阵 R9~R15 是同一份（16 枚、签名相同）、商店级别冻结在 5；
            // P4 开局就退，生命全程 0。内存里留下的是**冻结的旧条目**，不是托管在打。
            // 但每拍仍能读到它 —— 不挡的话记录会把它按新回合重复写，看板上「退了的人每回合还满编」。
            let mut frozen = false;
            if in_match && (1..=15).contains(&round) {
                // `None` = 这一拍没读到 → **不判离线、不冻结**（读失败不能当成掉线）
                match b.connect {
                    Some(true) => {
                        self.offline_since.remove(&b.index);
                    }
                    Some(false) => {
                        let first_off = *self.offline_since.entry(b.index).or_insert(round);
                        frozen = round > first_off;
                    }
                    None => {
                        // 读不到不*判*离线，但**已经判过离线的人**也别因为这一拍读不到就把冻结的
                        // 旧数据写进新回合（2026-12-01 23:37 那局：P2 开局就退，R1 已经标了离线，
                        // 后面某一拍 `connectStateType` 没读到 → 又给 P2 写了条 R15 空行）。
                        if let Some(first_off) = self.offline_since.get(&b.index) {
                            frozen = round > *first_off;
                        }
                    }
                }
            }
            if !frozen && (1..=15).contains(&round) {
                let has_board = !b.chess.is_empty() || !b.bonds.is_empty() || b.shop_lv > 0;
                let has_hp = b.hp > 0;
                if has_board || has_hp {
                    // **布阵以「进入战斗后的那一拍」为准**（ADR-0117）：
                    //   ① 这一拍是作战 / 联防 / 首领战，且站位可信 → 写进去并**锁定**这一回合；
                    //   ② 已锁定 → 之后备战 / 结算那几拍不再覆盖：备战期玩家本来就会挪棋子
                    //      （正常操作），换回合前后读到的可能是下一回合的调整中状态；
                    //   ③ 没锁定时：已有可信站位，就不让「这一拍没读到站位」的覆盖掉它。
                    let key = (round, b.index);
                    let battle = matches!(state, 4 | 5 | 6 | 100 | 104);
                    let known = b.chess.iter().any(|c| c.pos_known);
                    let locked = self.board_locked.contains(&key);
                    let cell = self
                        .rounds
                        .entry(key)
                        .or_insert_with(|| (Vec::new(), Vec::new(), 0, None, None, None));
                    let existing_known = cell.0.iter().any(|c| c.pos_known);
                    if has_board && !locked && (!existing_known || known) {
                        cell.0 = b.chess.clone();
                        cell.1 = b.bonds.clone();
                        if b.shop_lv > 0 {
                            cell.2 = b.shop_lv;
                        }
                        if battle && known {
                            self.board_locked.insert(key);
                        }
                    }
                    // 生命首末（用户 2026-12-01：「全员掉血的回合明细」）：
                    // 第一次读到记首，之后每拍刷末。
                    if has_hp {
                        if cell.3.is_none() {
                            cell.3 = Some(b.hp);
                        }
                        cell.4 = Some(b.hp);
                    }
                }
                // **回合边界掉血算回上一回合**：客户端在回合切换那一拍才把血扣掉，新回合第一次
                // 读到就已经是扣过的值 —— 只按首末会把掉血算给新回合（2026-12-01 R7/R8 就是这么丢的）。
                let prev = if b.hp > 0 {
                    self.last_hp.insert(b.index, (round, b.hp))
                } else {
                    None
                };
                if let Some((prev_round, prev_hp)) = prev {
                    if prev_round != round && prev_round > 0 && b.hp > 0 && b.hp < prev_hp {
                        if let Some(cell) = self.rounds.get_mut(&(prev_round, b.index)) {
                            if cell.4.map(|e| e > b.hp).unwrap_or(true) {
                                cell.4 = Some(b.hp);
                            }
                        }
                    }
                }
            }
            self.players.insert(b.index, b);
        }
        let mut added: Vec<RecEscape> = Vec::new();
        for mut e in escapes {
            // 回合号没读到（0）时按「当前」算，别把明细丢在门外
            let r = if (1..=15).contains(&e.round) { e.round } else { round };
            // **顺路攒「实例 → 敌人」整场反查表**（见 `inst_enemy_seen` 注释）：
            // 这一对是游戏自己给的（`enemyInstId` + `enemyId`），自战漏的名字就靠它。
            // 归属认不出的条目（`owner<=0`）也照样是有效证据，所以放在归属过滤之前。
            if e.inst > 0 && !e.enemy.is_empty() {
                let k = (e.inst, e.token);
                match self.inst_enemy_seen.get(&k).cloned() {
                    None => {
                        self.inst_enemy_seen.insert(k, e.enemy.clone());
                    }
                    Some(known) if known != e.enemy => {
                        // 同一实例对不同敌人：说明这张表不能跨回合用，标记后永不再用
                        self.inst_enemy_bad.insert(k);
                    }
                    _ => {}
                }
            }
            // 归属认不出（客户端那份「召唤物条目」没有敌人名字、也没有 uidIndex）：
            // 拿实例 id 到「自己作战漏掉的实例全集」里查 —— 查到就是自己漏的；
            // 查不到宁可丢（不能瞎安给某个人）。
            if e.owner <= 0 {
                if e.inst > 0 && self.self_escape_insts.contains(&e.inst) && self_index > 0 {
                    e.owner = self_index;
                } else {
                    continue;
                }
            }
            // 去重键：**同一只怪只记一次**（`enemyInstId`）。实例没读到（≤0）时退回「回合」，
            // 宁可多记一条，也不把两只同类型怪并成一只。
            //
            // ⚠️ 身份只看 `(归属, 实例号)`，**不看 token / 名字**：同一只怪的两份来源可能对
            // `isToken` 有分歧（2026-12-10 R3 自制投石机：服务端说 `token=true`、客户端说
            // `false`，旧键把一只记成两条 —— 界面上就是「同一只怪一条带召唤、一条不带」）。
            // 实例号整场唯一，所以这两条一定是同一只；先记的那条算数（状态那份在前）。
            let inst = if e.inst > 0 { e.inst } else { -r.max(1) };
            if e.inst > 0 {
                if let Some(old) = self
                    .escapes
                    .keys()
                    .find(|(o, i, _, _)| *o == e.owner && *i == inst)
                    .cloned()
                {
                    // 已经记过：名字晚到就补上（token 不覆盖，先记的算数）
                    if old.3.is_empty() && !e.enemy.is_empty() {
                        if let Some(round) = self.escapes.remove(&old) {
                            self.escapes
                                .insert((e.owner, inst, old.2, e.enemy.clone()), round);
                        }
                    }
                    continue;
                }
            }
            let key = (e.owner, inst, e.token, e.enemy.clone());
            if let std::collections::btree_map::Entry::Vacant(slot) = self.escapes.entry(key) {
                slot.insert(r);
                let mut rec = e;
                rec.round = r;
                rec.inst = if inst > 0 { inst } else { 0 };
                added.push(rec);
            }
        }
        added
    }

    /// 记下一回合的**自战漏怪只数**（老采集端：`leaks.jsonl` 不存在 / 原文没解出来时，
    /// 只有 `stats.json` 里的 `337` 计数可用）。累加语义：每漏一只发一条，按增量加。
    ///
    /// 用户 2026-11-30：「我要的是自己漏的怪的」—— 内存里 `SelfBattleRoundStatus` 这版读不到
    /// （恒 0/0/0），`helpBattleInfo` 又只在联防时才有；抓包的 `337` 是本机自己上报的，
    /// **跟有没有联防无关**，是这条需求唯一完整可靠的来源。
    fn note_self_leak_count(&mut self, round: i32, count: i32) {
        if !(1..=15).contains(&round) || count <= 0 {
            return;
        }
        *self.self_leaks.entry(round).or_insert(0) += count;
    }

    /// 记下自己作战漏掉的**一只**（`337` 正文 `enemyInstId`）。返回是不是新记到的。
    ///
    /// 用户 2026-12-01：「自战漏只有数量，没有明细，还不如之前」—— 同一份 `337` 正文里
    /// 有 `enemyInstId`，配上「本回合应出」的 `instIdList` 就能标出**漏的是哪只**。
    fn note_self_escape(&mut self, round: i32, key: i64, esc: RecSelfEscape) -> bool {
        if !(1..=15).contains(&round) {
            return false;
        }
        // 实例 id 全集：联防列表里认不出归属的「召唤物条目」靠它补回自己名下
        if esc.inst > 0 {
            self.self_escape_insts.insert(esc.inst);
        }
        let slot = self.self_escapes.entry(round).or_default();
        match slot.entry(key) {
            std::collections::btree_map::Entry::Vacant(v) => {
                v.insert(esc);
                true
            }
            std::collections::btree_map::Entry::Occupied(mut o) => {
                // 先到的那条可能还没反查出敌人 id；后面补上
                if o.get().enemy.is_empty() && !esc.enemy.is_empty() {
                    o.get_mut().enemy = esc.enemy;
                }
                false
            }
        }
    }

    /// 把这一拍读到的「本回合应出」`inst → enemyId` 映射补到还没反查出来的自战漏怪上。
    ///
    /// 为什么要补：`337` 可能比 `selfBattleInfo`（应出那份）先到一拍，或者那一拍的
    /// `selfBattleInfo` 正好没读到。返回补上了几条。
    fn resolve_self_escapes(&mut self, map: &BTreeMap<i32, String>) -> usize {
        // 三条证据，按可信度排：
        // ① 「本回合应出」`instIdList`（`selfBattleInfo`，服务端算好的那份）；
        // ② 联防流水里**同一回合**同一实例的敌人 id（`(回合, inst, 召唤)`，最精确）；
        // ③ 联防流水攒下来的**整场**反查表（`inst_enemy_seen`）——
        //    实例号整场唯一（召唤物是 32 位编码），所以跨回合也指同一只怪；对不上的那些
        //    （`inst_enemy_bad`）一律不用。
        //
        // ⚠️ 2026-12-01 用户报错：R8 的自战漏里出现了「深溟潮涌者」，实际那回合漏的是
        // 萨卡兹骸骨卫士长 / 萨卡兹子裔寄生者 / 大君之赐。根因是实例号被截断成低 16 位，
        // 截断值在不同回合撞车（R4 的 257 与 R8 的 257）→ 修在 `pick_self_inst`，
        // 这里再加一道「同实例对不同敌人就不用」的保险。
        let mut from_escapes: BTreeMap<(i32, i32, bool), String> = BTreeMap::new();
        for ((_owner, inst, token, enemy), round) in &self.escapes {
            if *inst > 0 && !enemy.is_empty() && (1..=15).contains(round) {
                // 同一 (回合, 实例) 出现两种名字 → 这一格不可信，写空串占位
                match from_escapes.get(&(*round, *inst, *token)) {
                    None => {
                        from_escapes.insert((*round, *inst, *token), enemy.clone());
                    }
                    Some(known) if known != enemy => {
                        from_escapes.insert((*round, *inst, *token), String::new());
                    }
                    _ => {}
                }
            }
        }
        if map.is_empty() && from_escapes.is_empty() && self.inst_enemy_seen.is_empty() {
            return 0;
        }
        let mut filled = 0;
        for (round, slot) in self.self_escapes.iter_mut() {
            for esc in slot.values_mut() {
                if !esc.enemy.is_empty() || esc.inst <= 0 {
                    continue;
                }
                let key = (esc.inst, esc.token);
                let pick = map
                    .get(&esc.inst)
                    .or_else(|| {
                        from_escapes
                            .get(&(*round, esc.inst, esc.token))
                            .filter(|s| !s.is_empty())
                    })
                    .or_else(|| {
                        if self.inst_enemy_bad.contains(&key) {
                            None
                        } else {
                            self.inst_enemy_seen.get(&key)
                        }
                    });
                if let Some(enemy) = pick {
                    esc.enemy = enemy.clone();
                    filled += 1;
                }
            }
        }
        filled
    }

    /// 吃下一拍「悬赏归属」：`preparationStatus` 是每人一条的，每条带这位玩家因悬赏加来的怪。
    ///
    /// 回合号没读到（0）或超出 1~15 就丢掉 —— 归属是按回合记的，记错回合比不记更糟。
    fn absorb_bounty(&mut self, round: i32, players: &[LiveBountyPlayer]) {
        if !(1..=15).contains(&round) || players.is_empty() {
            return;
        }
        for p in players {
            if p.uid <= 0 {
                continue;
            }
            // **这一位这一回合以最新一拍为准**：先把旧的整组删掉再写。
            // 2026-11-26 实机：R11 自己选的是「重弩突袭者」，屏上先显示成「拥霜羽兽」、后来自愈 ——
            // 原因是两拍之间 `preparationStatus` 换了对象（读到过别人的/上一回合的那一份），
            // 而这里原来是 `insert`，两份都留着 → 卡上同时挂两条、看起来就是「显示错了」。
            self.bounties
                .retain(|(r, u, _), _| !(*r == round && *u == p.uid));
            for e in &p.enemies {
                self.bounties
                    .insert((round, p.uid, e.enemy_id.clone()), e.count);
            }
        }
    }

    /// 吃下一拍「**谁选了第几张**」（机变阶段 `playersQueue` / `playerQueue` 的直接答案）。
    ///
    /// 与 `absorb_bounty` 的区别：那条是**反推**（谁因悬赏多了什么怪，纯增益类读不到），
    /// 这条是**直接读**（选了哪张卡），所以两者都留着 —— 界面上一份是「因悬赏多了 X」，
    /// 一份是「选了 Y」，互相对得上就能确认，对不上就说明有信息缺失。
    fn absorb_sp_picks(&mut self, round: i32, picks: &[LiveSpPick], in_sp_phase: bool) {
        if !(1..=15).contains(&round) || picks.is_empty() {
            return;
        }
        for p in picks {
            if p.uid <= 0 || p.choice < 0 {
                continue; // 还没选 / 序号不对
            }
            let Some(unit) = p.unit_id.as_ref() else { continue };
            if in_sp_phase {
                self.picks.insert((round, p.uid), (unit.clone(), p.slot_id));
                continue;
            }
            // **不在「悬赏决策」阶段**（`state=2`）时，这份 `playersQueue` 多半是上一档留下来的
            // —— 2026-11-28 20:12 那局就把它逐回合记了 13 遍（R3 的选卡被记到 R3~R8，R9 的记到
            // R9~R10，R11 的记到 R11~R15）。所以这时**只补记还没有选卡的人**（HUD 中途打开、
            // 错过了 `state=2` 的那一拍），不按当前回合重复写。
            if !self.picks.keys().any(|(_, uid)| *uid == p.uid) {
                self.picks.insert((round, p.uid), (unit.clone(), p.slot_id));
            }
        }
    }

    /// **首领回合的干员输出**（ADR-0116）：`bossDamageList` 每拍整表给。
    ///
    /// 这份列表**恒为前三名**（排名会换人，掉出前三的那位伤害就看不到了），所以这里按回合
    /// 留**最后一拍**的榜单（`insert` 覆盖），不做「曾上榜」的并集 —— 那会让人以为是全量。
    /// 每位玩家的总伤害是另一格（`bossDamageRatio`），只增不减，取最大值。
    ///
    /// **换战斗就整份顶掉**（ADR-0147）：`bossHp` 是这场首领的总生命、战斗期间恒定，换战斗就变。
    /// 回合号翻到下一回合时客户端还没清 `bossDamageList`，那几拍挂着的是**上一场**的榜 ——
    /// 只看「总量只增不减」的话，新一场的真榜（从小数往上长）永远顶不掉它。
    /// **上行「每棋子实例对领袖伤害」**（ADR-0204 §17）：按 `(回合, 玩家, 实例)` 取最大值。
    fn absorb_boss_hits(&mut self, round: i32, rows: &[LiveBossHit]) {
        if !(1..=15).contains(&round) || rows.is_empty() {
            return;
        }
        let e = self.boss_hits.entry(round).or_default();
        for r in rows {
            if r.inst <= 0 || r.damage <= 0 {
                continue;
            }
            let v = e.entry((r.player, r.inst)).or_insert((0, 0, 0));
            v.0 = v.0.max(r.damage);
            v.1 = v.1.max(r.hits);
            v.2 = v.2.max(r.max_hit);
        }
    }

    fn absorb_boss_damage(
        &mut self,
        round: i32,
        rows: &[LiveBossDamageRow],
        boss_hp: i32,
        players: &[LiveBossPlayerDamage],
        hp_ratio: f32,
    ) {
        if !(1..=15).contains(&round) {
            return;
        }
        if !rows.is_empty() {
            let mut v: Vec<(i32, i32, i64)> = rows
                .iter()
                .filter(|r| r.uid > 0 && r.chess >= 0 && r.damage > 0)
                .map(|r| (r.uid, r.chess, r.damage))
                .collect();
            v.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
            // 这一份属于哪一场战斗：传进来的是**本回合见到的 `bossHp` 最大值**（`boss_hp_ceiling`），
            // 战斗期间恒定、换一场战斗就变大（2026-12-10：R14 26,285,550 → R15 32,372,730）。
            // 读到 0（没读到）时不分场，按老口径走。
            let new_battle = boss_hp > 0
                && self
                    .boss_damage_hp
                    .get(&round)
                    .map(|h| boss_hp > *h)
                    .unwrap_or(false);
            let sum = |x: &Vec<(i32, i32, i64)>| x.iter().map(|r| r.2).sum::<i64>();
            // 换成**更完整 / 更大**的那一拍：榜单只增不减，收场那几拍偶尔读到半张表，
            // 不能让它把整张榜替换掉。
            //
            // 换了战斗则是另一回事：**只有比上一场小的那一份**才算新榜（新榜从 0 往上长）。
            // 换战斗的那一拍客户端可能还没清表 —— 读到的是上一场的收尾数（更大），
            // 那就先**清空**这一回合，等下一拍的真榜（否则它会被「只增不减」钉死）。
            let mut stale_after_new_battle = false;
            let replace = match self.boss_damage.get(&round) {
                None => true,
                Some(prev) => {
                    let ps = sum(prev);
                    if new_battle {
                        if sum(&v) < ps {
                            true
                        } else {
                            stale_after_new_battle = true;
                            false
                        }
                    } else {
                        v.len() >= prev.len() && sum(&v) >= ps
                    }
                }
            };
            if stale_after_new_battle {
                self.boss_damage.remove(&round);
            }
            if replace {
                self.boss_damage.insert(round, v);
                if boss_hp > 0 {
                    let e = self.boss_damage_hp.entry(round).or_insert(boss_hp);
                    *e = (*e).max(boss_hp);
                }
            }
        }
        for p in players {
            if p.uid <= 0 || p.ratio < 0.0 {
                continue;
            }
            let e = self.boss_players.entry((round, p.uid)).or_insert((0.0, 0));
            if p.damage > e.1 {
                *e = (p.ratio, p.damage);
            }
        }
        if boss_hp > 0 {
            let e = self.boss_hp.entry(round).or_insert(0);
            if boss_hp > *e {
                *e = boss_hp;
            }
        }
        if hp_ratio >= 0.0 {
            let e = self.boss_hp_ratio.entry(round).or_insert(hp_ratio);
            *e = e.min(hp_ratio);
        }
    }

    /// **服务端按玩家统计的对领袖伤害**（`LivePlayer.bossDamage`，ADR-0204 §16 / ADR-0223）：
    /// 按 `(回合, 玩家)` 取最大值。
    fn absorb_boss_server(&mut self, round: i32, players: &[LivePlayer]) {
        if !(1..=15).contains(&round) {
            return;
        }
        for p in players {
            if p.uid <= 0 || p.boss_damage <= 0 {
                continue;
            }
            let e = self.boss_server_damage.entry((round, p.uid)).or_insert(0);
            *e = (*e).max(i64::from(p.boss_damage));
        }
    }

    /// **逐事件的伤害聚合**（ADR-0116 §6）：按回合整份替换（同场战斗里只增）。
    fn note_damage_pairs(&mut self, round: i32, pairs: &[LiveDamagePair]) {
        if !(1..=15).contains(&round) || pairs.is_empty() {
            return;
        }
        let map = self.damage_pairs.entry(round).or_default();
        map.clear();
        for p in pairs {
            if p.damage > 0.0 {
                map.insert((p.source.clone(), p.target.clone()), p.damage);
            }
        }
    }

    /// **每名干员的总输出 + 按伤害类型分桶**（ADR-0116 §8 / ADR-0136）：同一回合内取**最大值**
    /// （这一格是累计值，结算那几拍客户端已经清表，读到的是空表）。
    ///
    /// **每一回合都留**（ADR-0136）：用户 2026-12-07 定的是「记录里只保留 R14/15 的输出」，
    /// 但伤害类型分桶只在**能对回是哪一回合**时才有意义 —— 悬停上看到的是本回合那份，
    /// 落盘里没有它就等于「看得到、回看不到」。多出来的量很小（15 回合 × 约 8 名干员 ≈ 十几 KB），
    /// 记录页那边仍按自己的口径只画 R14/15。
    fn note_char_output(&mut self, round: i32, rows: &[LiveCharOutput]) {
        if rows.is_empty() || round <= 0 {
            return;
        }
        let map = self.char_output.entry(round).or_default();
        for r in rows {
            if r.damage <= 0.0 {
                continue;
            }
            let e = map
                .entry(r.char_id.clone())
                .or_insert((0.0, Vec::new(), 0.0, 0.0));
            if r.damage > e.0 {
                e.0 = r.damage;
                e.1 = r.by_type.clone();
                // 召唤物那部分与总输出同一拍取：总数换了一份，它也得跟着换，
                // 否则会出现「总数是后一拍的、召唤物是前一拍的」。
                e.3 = r.summon;
            } else if r.summon > e.3 {
                // 总数没涨、召唤物更多（结算前最后几拍可能出现）→ 单独取最大
                e.3 = r.summon;
            }
            // 单次最高也是只增的，但那与「总输出取哪一拍」无关 —— 两边各自取最大，
            // 免得漏掉「总输出没变、这一拍才读到更大的单次」这种情况。
            if r.max_hit > e.2 {
                e.2 = r.max_hit;
            }
        }
    }

    /// 导出成给前端的那一份。
    fn snapshot(&self, self_index: i32) -> Records {
        let mut players: Vec<RecPlayer> = self
            .players
            .values()
            .map(|b| RecPlayer {
                index: b.index,
                name: b.name.clone(),
                band: b.band.clone(),
                hp: b.hp,
                shop_lv: b.shop_lv,
                chess: b.chess.clone(),
                bonds: b.bonds.clone(),
                rounds: Vec::new(),
                bands: Vec::new(),
                escaped: Vec::new(),
                self_leaks: Vec::new(),
                online: b.connect,
                offline_at: self.offline_since.get(&b.index).copied(),
            })
            .collect();
        // **只有昵称 / 策略、还没有布阵**时也要给出去（2026-11-27 用户：「准备阶段服务器的数据应该
        // 下发了，但 hud 依然没有更新可更新的数据」）。
        //
        // `StaticScenePlayerData`（4 位的昵称 + 策略）比 `RunTimeScenePlayerData`（布阵 / 血 / 金币）
        // 出现得早：匹配成功、选策略那一屏就已经在了，而布阵要进对局才有。以前只在 `players`
        // （来自布阵那份）里出人，于是那一段什么都画不出来 —— 明明「谁跟谁打、各自什么策略」已经有了。
        for (index, (name, band)) in &self.names {
            if players.iter().any(|p| p.index == *index) {
                continue;
            }
            players.push(RecPlayer {
                index: *index,
                name: name.clone(),
                band: band.clone(),
                hp: 0,
                shop_lv: 0,
                chess: Vec::new(),
                bonds: Vec::new(),
                rounds: Vec::new(),
                bands: Vec::new(),
                escaped: Vec::new(),
                self_leaks: Vec::new(),
                online: None,
                offline_at: self.offline_since.get(index).copied(),
            });
        }
        for ((round, index), (chess, bonds, shop_lv, hp_start, hp_end, hp_lost)) in &self.rounds {
            if let Some(p) = players.iter_mut().find(|p| p.index == *index) {
                p.rounds.push(RecRound {
                    round: *round,
                    chess: chess.clone(),
                    bonds: bonds.clone(),
                    shop_lv: *shop_lv,
                    hp_start: *hp_start,
                    hp_end: *hp_end,
                    // 掉血：**以生命首末相减为准**。回合边界那笔已经回补到上一回合（见 absorb），
                    // 2026-12-01 用户核对：R6 −1、R8 −6/−10 正是 29→28、28→22 这种差。
                    // ⚠️ 服务端 `status+0x68` 的 `[uid,cost]` 表**晚一拍**才出现（我们在 R7 读到
                    // 的其实是 R6 的掉血），按它记会整体错一回合（用户：「实际是在 R6,R8 漏的怪」），
                    // 所以只在这一回合的生命没读到时兜底。
                    hp_lost: match (*hp_start, *hp_end) {
                        (Some(a), Some(b)) if a >= b => Some(a - b),
                        _ => *hp_lost,
                    },
                    battle_secs: self.battle_secs.get(round).copied().filter(|s| *s > 0.0),
                    // 游戏内时长（ADR-0163）：DPS 的分母；老存档没有这一格
                    game_secs: self.game_secs.get(round).copied().filter(|s| *s > 0.0),
                });
            }
        }
        // 策略 / 指令的变化点：按回合升序压成「变了才记一条」（见 `band_points_of`）
        for p in players.iter_mut() {
            let pts: Vec<(i32, Option<String>, Option<String>)> = self
                .bands
                .iter()
                .filter(|((_, idx), _)| *idx == p.index)
                .map(|((round, _), (band, skill))| (*round, band.clone(), skill.clone()))
                .collect();
            p.bands = band_points_of(pts);
            // 只从抓包 / 内存知道初始策略、还没有任何回合的点：至少把「初始策略」摆出来
            if p.bands.is_empty() {
                if let Some(band) = p.band.clone() {
                    p.bands.push(RecBandPoint { round: 1, band: Some(band), skill: None });
                }
            }
        }
        let mut escapes: Vec<RecEscape> = self
            .escapes
            .iter()
            .map(|((owner, inst, token, enemy), round)| RecEscape {
                round: *round,
                owner: *owner,
                enemy: enemy.clone(),
                token: *token,
                inst: if *inst > 0 { *inst } else { 0 },
            })
            .collect();
        escapes.sort_by(|a, b| a.round.cmp(&b.round).then_with(|| a.owner.cmp(&b.owner)).then_with(|| a.enemy.cmp(&b.enemy)));
        for p in players.iter_mut() {
            p.escaped = escapes.iter().filter(|e| e.owner == p.index).cloned().collect();
        }
        // 自战漏怪只有本人有（别人的场次本机不模拟）：按回合附到自己那张卡上。
        // 每一回合 = 只数（计数增量）+ **明细**（`337` 正文的 `enemyInstId` 反查出来的敌人 id）。
        if self_index > 0 {
            for p in players.iter_mut() {
                if p.index != self_index {
                    continue;
                }
                let mut rounds: std::collections::BTreeSet<i32> =
                    self.self_leaks.keys().copied().collect();
                rounds.extend(self.self_escapes.keys().copied());
                p.self_leaks = rounds
                    .into_iter()
                    .map(|r| {
                        let mut escapes: Vec<RecSelfEscape> = self
                            .self_escapes
                            .get(&r)
                            .map(|m| m.values().cloned().collect())
                            .unwrap_or_default();
                        escapes.sort_by(|a, b| {
                            a.inst.cmp(&b.inst).then_with(|| a.enemy.cmp(&b.enemy))
                        });
                        // 只数以「计数增量」与「明细条数」里大的那个为准：
                        // 老采集端只有前者，新采集端两者都有（明细可能少几条没反查出来的）。
                        let count = self
                            .self_leaks
                            .get(&r)
                            .copied()
                            .unwrap_or(0)
                            .max(escapes.len() as i32);
                        RecSelfLeak {
                            round: r,
                            count,
                            escapes,
                        }
                    })
                    .collect();
            }
        }
        players.sort_by_key(|p| p.index);
        let bounties: Vec<RecBounty> = self
            .bounties
            .iter()
            .map(|((round, owner, enemy_id), count)| RecBounty {
                round: *round,
                owner: *owner,
                enemy_id: enemy_id.clone(),
                count: *count,
            })
            .collect();
        let picks: Vec<RecPick> = self
            .picks
            .iter()
            .map(|((round, owner), (unit_id, slot))| RecPick {
                round: *round,
                owner: *owner,
                unit_id: unit_id.clone(),
                slot: *slot,
            })
            .collect();
        // **首领回合的干员输出**（ADR-0116）：按回合、伤害从高到低排好再给前端
        let mut boss_damage: Vec<RecBossDamage> = Vec::new();
        for (round, rows) in self.boss_damage.iter() {
            for (owner, chess, damage) in rows {
                boss_damage.push(RecBossDamage {
                    round: *round,
                    owner: *owner,
                    chess: *chess,
                    damage: *damage,
                });
            }
        }
        let boss_hp: Vec<RecBossHp> = self
            .boss_hp
            .iter()
            .map(|(round, hp)| RecBossHp {
                round: *round,
                hp: *hp,
                ratio: self.boss_hp_ratio.get(round).copied(),
            })
            .collect();
        let boss_server_damage: Vec<RecBossServerDamage> = self
            .boss_server_damage
            .iter()
            .map(|((round, owner), damage)| RecBossServerDamage {
                round: *round,
                owner: *owner,
                damage: *damage,
            })
            .collect();
        let boss_hits: Vec<RecBossHit> = self
            .boss_hits
            .iter()
            .flat_map(|(round, map)| {
                map.iter()
                    .map(move |((player, inst), (damage, hits, max_hit))| RecBossHit {
                        round: *round,
                        player: *player,
                        inst: *inst,
                        damage: *damage,
                        hits: *hits,
                        max_hit: *max_hit,
                    })
            })
            .collect();
        let boss_players: Vec<RecBossPlayerDamage> = self
            .boss_players
            .iter()
            .map(|((round, owner), (ratio, damage))| RecBossPlayerDamage {
                round: *round,
                owner: *owner,
                ratio: *ratio,
                damage: *damage,
            })
            .collect();
        let mut damage_pairs: Vec<RecDamagePair> = Vec::new();
        for (round, map) in self.damage_pairs.iter() {
            for ((source, target), damage) in map {
                damage_pairs.push(RecDamagePair {
                    round: *round,
                    source: source.clone(),
                    target: target.clone(),
                    damage: *damage,
                });
            }
        }
        let mut char_output: Vec<RecCharOutput> = Vec::new();
        for (round, map) in self.char_output.iter() {
            for (char_id, (damage, by_type, max_hit, summon)) in map {
                char_output.push(RecCharOutput {
                    round: *round,
                    char_id: char_id.clone(),
                    damage: *damage,
                    max_hit: *max_hit,
                    by_type: by_type.clone(),
                    summon: *summon,
                });
            }
        }
        char_output.sort_by(|a, b| {
            a.round.cmp(&b.round).then_with(|| b.damage.partial_cmp(&a.damage).unwrap_or(std::cmp::Ordering::Equal))
        });
        // **联防兜怪**（ADR-0218）：每回合一行（见过 state=5 的回合 ∪ 有击杀 / 再漏 / 池子的回合）。
        let mut help_rounds: std::collections::BTreeSet<i32> = self.help_rounds.clone();
        help_rounds.extend(self.help_kills.keys().copied());
        help_rounds.extend(self.help_escaped.keys().copied());
        help_rounds.extend(self.help_pool.keys().copied());
        let help_battles: Vec<RecHelpBattle> = help_rounds
            .into_iter()
            .map(|round| {
                let mut kills: Vec<RecHelpKill> = self
                    .help_kills
                    .get(&round)
                    .map(|m| {
                        m.iter()
                            .map(|(player, count)| RecHelpKill { player: *player, count: *count })
                            .collect()
                    })
                    .unwrap_or_default();
                kills.sort_by_key(|k| k.player);
                RecHelpBattle {
                    round,
                    pool: self.help_pool.get(&round).copied().unwrap_or(0),
                    escaped: self.help_escaped.get(&round).copied().unwrap_or(0),
                    kills,
                }
            })
            .collect();
        // 商店流水（ADR-0232）：拍到的顺序本来就是发送顺序；这里按 (回合, refreshSeq)
        // 稳定排一遍，换回合边界那几拍也不让界面看到倒序。
        let mut shop_refreshes = self.shop_refreshes.clone();
        shop_refreshes.sort_by_key(|r| (r.round, r.seq));
        let mut shop_buys = self.shop_buys.clone();
        shop_buys.sort_by_key(|b| (b.round, b.seq));
        let mut shop_sells = self.shop_sells.clone();
        shop_sells.sort_by_key(|s| (s.round, s.seq));
        Records {
            self_index,
            players,
            escapes,
            bounties,
            picks,
            item_uses: self.item_uses.clone(),
            shop_refreshes,
            shop_buys,
            shop_sells,
            bond_layers: prep_bond_layers(self.key),
            boss_damage,
            boss_hp,
            boss_hits,
            boss_players,
            boss_server_damage,
            damage_pairs,
            char_output,
            help_battles,
            trophy: self.trophy,
            settle: self.settle.clone(),
            // 称号由结算探针落盘后补写（ADR-0192），快照这一刻还没有
            titles: Vec::new(),
        }
    }
}

/// 记录本（全局：要活过 `stop()` 与重扫，否则一收起 HUD 历史就没了）。
#[cfg(target_os = "windows")]
static RECORD_BOOK: OnceLock<Mutex<Option<RecBook>>> = OnceLock::new();

/// 落盘认领号的发号器（ADR-0214）。
#[cfg(target_os = "windows")]
static SAVE_CLAIM_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// 提交一次落盘认领：只有 token 仍属于当前这一局的 `RecBook` 时才写 `saved_path`。
///
/// 失败时传 `None`，只清掉认领；下一拍会再试。token 不匹配（换局了 / 别的 worker 接管）时
/// 什么都不改，旧 worker 不能把新一局的 `saved_path` 写脏。
#[cfg(target_os = "windows")]
fn commit_save_claim(token: u64, saved_path: Option<&str>) {
    let mut g = RECORD_BOOK
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let Some(b) = g.as_mut() else { return };
    if b.save_claim != Some(token) {
        return;
    }
    b.save_claim = None;
    if let Some(path) = saved_path {
        b.saved_path = Some(path.to_string());
    }
}

/// 落盘认领的 RAII guard：写失败 / panic 时自动清掉，避免同一局一直被锁在「正在写」。
#[cfg(target_os = "windows")]
struct SaveClaim {
    token: u64,
    finished: bool,
}

#[cfg(target_os = "windows")]
impl SaveClaim {
    fn new(token: u64) -> Self {
        Self {
            token,
            finished: false,
        }
    }

    fn finish(mut self, saved_path: Option<&str>) {
        commit_save_claim(self.token, saved_path);
        self.finished = true;
    }
}

#[cfg(target_os = "windows")]
impl Drop for SaveClaim {
    fn drop(&mut self) {
        if !self.finished {
            commit_save_claim(self.token, None);
        }
    }
}

/// 客户端漏怪条目「认不出归属」的现场只写一次日志（不然每拍都刷）。
#[cfg(target_os = "windows")]
static CHAIN_ESCAPE_SURVEYED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// 抓包 `337`（`SelfBattleEnemyEscapeUp`）上一次看到的累计值 —— 老采集端（没有正文）时用它算增量。
#[cfg(target_os = "windows")]
static LAST_337: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// 「这一局的漏怪事件从哪一刻开始算」的毫秒下界（`start()` 时置成当前时间）。
///
/// `leaks.jsonl` 是跨局追加的：不加下界，上一局的 `337` 会在新局第一拍被当成这一局的漏怪。
#[cfg(target_os = "windows")]
static LEAK_CUTOFF_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// 已经处理过的 `337`（`(毫秒, 正文)`）。`leaks.jsonl` 每次都是整份读，靠它去重。
#[cfg(target_os = "windows")]
fn seen_leaks() -> &'static Mutex<std::collections::BTreeSet<(u64, String)>> {
    static SEEN: OnceLock<Mutex<std::collections::BTreeSet<(u64, String)>>> = OnceLock::new();
    SEEN.get_or_init(|| Mutex::new(std::collections::BTreeSet::new()))
}

/// 一条 `337` 正文解出来的东西：`enemyInstId` 候选 + 是不是召唤物。
#[cfg(any(target_os = "windows", test))]
#[derive(Clone, Debug, Default, PartialEq)]
struct SelfEscapeWire {
    /// 候选按「最像」排序（调用方用同一回合「应出」的 `instIdList` 反查挑第一个命中的）
    inst_candidates: Vec<i32>,
    token: bool,
}

/// 解一条 `337` 正文（`leaks.jsonl` 里的 `hex`）。
///
/// 正文只有 5 字节，实机样本是 `0000012000` 这种：实测正文里是
/// `[u16 ?][u16 enemyInstId][u8 isToken]`（`0000012000` → inst = `0x0120` = 288），
/// 也有 `[u32 enemyInstId][u8 isToken]` 的排布（早期样本）。所以这里**给候选**：
/// 调用方拿同一回合「应出」的 `instIdList` 反查，命中哪个就用哪个 —— 不靠猜偏移。
#[cfg(any(target_os = "windows", test))]
fn parse_337(hex: &str) -> Option<SelfEscapeWire> {
    let s = hex.trim();
    if s.len() < 6 || s.len() % 2 != 0 {
        return None;
    }
    let b = s.as_bytes();
    let mut bytes = Vec::with_capacity(s.len() / 2);
    let mut i = 0;
    while i + 1 < b.len() {
        let hi = (b[i] as char).to_digit(16)?;
        let lo = (b[i + 1] as char).to_digit(16)?;
        bytes.push((hi * 16 + lo) as u8);
        i += 2;
    }
    if bytes.len() < 4 {
        return None;
    }
    // **正文就是 `[u32 BE enemyInstId][u8 isToken]`**（2026-12-01 实机用「召唤物」样本钉死）：
    //   普通：`0000018b00` → 395；`0000012000` → 288；`0000022e00` → 558
    //   召唤：`0014010101` → 1310977、`0014020101` → 1311233、`0014030101` → 1311489、
    //         `0014040101` → 1311745（同一只召唤者的 4 只，差 0x100）
    // 召唤物的实例号是 **32 位编码**（`召唤者 inst << 16 | 序号 << 8 | 1`），所以既有 655617
    // （`000a010101`，召唤者 inst=10）这种，也有 1310977（召唤者 inst=20）——**没有「65536 以上」这种上限**。
    // 以前先按 u16@2 试，于是这些编码被截成低 16 位（257 / 513 / 769 / 1025），数量算进去了、
    // 名字却反查不到，还会跟别的回合的同名截断值撞车。现在 u32 排第一，u16 那几种只留作兜底。
    let mut inst_candidates: Vec<i32> = Vec::new();
    inst_candidates.push(i32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]));
    if bytes.len() >= 5 {
        inst_candidates.push(i32::from_be_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]));
    }
    if bytes.len() >= 4 {
        inst_candidates.push(u16::from_be_bytes([bytes[2], bytes[3]]) as i32);
    }
    if bytes.len() >= 3 {
        inst_candidates.push(u16::from_be_bytes([bytes[0], bytes[1]]) as i32);
    }
    let token = bytes.len() >= 5 && bytes[4] != 0;
    Some(SelfEscapeWire { inst_candidates, token })
}

/// 从候选里挑 `enemyInstId`：先找「这一回合应出」映射里有的（最可信），
/// 都没有时按候选顺序取第一个合理正整数（正文自己解出来的，下一拍再补敌人 id）。
///
/// ⚠️ **不要给实例号设上限**。2026-12-01 那局 R8 的四只召唤物正文是 `0014010101`，
/// 实例号 = `0x00140101` = 1310977 —— 比旧上限 1e6 大，被判成「不合理」后退到被截断的
/// 低 16 位（257 / 513 / 769 / 1025）。拿截断值去查应出表 / 联防流水当然查不到名字，
/// 而且**不同回合的召唤物会撞在同一个截断值上**（R4 的 257 与 R8 的 257）—— 那正是
/// 「R8 冒出深溟潮涌者」的根因。召唤物的实例号是 32 位编码（`召唤者 inst << 16 | 序号 << 8 | 1`），
/// 只有 `<= 0` 才是非法。
#[cfg(any(target_os = "windows", test))]
fn pick_self_inst(cands: &[i32], map: &BTreeMap<i32, String>) -> Option<(i32, String)> {
    for c in cands {
        if let Some(enemy) = map.get(c) {
            return Some((*c, enemy.clone()));
        }
    }
    cands
        .iter()
        .copied()
        .find(|c| *c > 0)
        .map(|c| (c, String::new()))
}

/// 每回合记一行**漏怪流水读到了几条**（`status` 服务端那份 / 链上客户端那份各多少）。
///
/// 用户 2026-12-01 那局：R6 自己漏的那只（`inst=386`）靠流水条目的 `enemyInstId + enemyId`
/// 反查出了名字，而 R8 整回合 4 位玩家**一条流水都没有**（R7 15 条、R9 26 条），
/// 自战漏的 6 只于是全成了「未识别」。这条日志就是为了回答「整回合 0 条到底是
/// `status+0x58` 是空、还是链上那份没认出来」—— 下一局对着改，不再靠猜。
#[cfg(target_os = "windows")]
fn log_escape_diag(
    app: &tauri::AppHandle,
    h: w::Handle,
    status: Option<usize>,
    round: i32,
    n_status: usize,
    n_chain: usize,
) {
    use std::sync::Mutex;
    static LOGGED: Mutex<Option<std::collections::BTreeMap<i32, (u64, usize, usize)>>> =
        Mutex::new(None);
    if !(1..=15).contains(&round) {
        return;
    }
    let now = now_ms();
    let mut g = LOGGED.lock().unwrap_or_else(|e| e.into_inner());
    let map = g.get_or_insert_with(Default::default);
    // 回合倒退 = 换局：清掉上一局的行
    if map.keys().next_back().is_some_and(|r| *r > round) {
        map.clear();
    }
    let e = map.entry(round).or_insert((0, 0, 0));
    let first = e.0 == 0;
    let grown = n_status > e.1 || n_chain > e.2;
    let stale = now.saturating_sub(e.0) >= 5000;
    if !first && !(grown && stale) {
        return;
    }
    e.0 = now;
    e.1 = e.1.max(n_status);
    e.2 = e.2.max(n_chain);
    let (n1, n2) = (e.1, e.2);
    drop(g);
    let hbi = status.map(|a| w::rd_u64(h, a + 0x58).unwrap_or(0)).unwrap_or(0);
    let hbi_desc = if hbi == 0 {
        "空".to_string()
    } else {
        w::rd_u64(h, hbi as usize)
            .and_then(|k| w::class_name(h, k))
            .unwrap_or_else(|| "?".into())
    };
    crate::log_line(
        app,
        &format!(
            "[esc] R{round} 流水 status={n1} 链上={n2} hbi@0x58=0x{hbi:X}（{hbi_desc}）{}",
            if n1 + n2 == 0 {
                "  ← 这一回合一条都没有"
            } else {
                ""
            }
        ),
    );
}

/// 拿记录本（按「这一局的身份」决定要不要清空后重来）。
///
/// `key = None` = **这一拍没有能当身份的对象**（场景对象消失：R15 首领战 / 结算那几拍）。
/// 那时**必须沿用现有记录本**，不许拿别的对象顶替身份 —— 2026-11-27 实机就是这么中途把
/// 整局记录清掉、落盘成空文件的。要判换局，等下一拍有场景对象（强身份变了）或 seed 变了再说。
#[cfg(target_os = "windows")]
fn record_book(key: Option<u64>, seed: i32) -> std::sync::MutexGuard<'static, Option<RecBook>> {
    let mut g = RECORD_BOOK
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let key = key.unwrap_or(0);
    let stale = match g.as_ref() {
        None => true,
        Some(b) => {
            // **换局只认 `seed`**（两边都读到、且不同才算；0 = 还没读到）。
            //
            // 2026-11-28 21:00 那局实测：场景对象在一局中途会被重建（「对局根对象没了」→ 重扫到
            // 新地址），地址一变 `key_changed` 就成立 → 记录本整本清空 → 落盘的记录只剩最后
            // 6 个回合（R5~R10，前面 4 个回合没了）。`SceneGameData` 地址不是「这一局的身份」，
            // `stageSeed` 才是：同一局里它不变，换局才变。
            let seed_changed = seed != 0 && b.seed != 0 && b.seed != seed;
            // 地址变了**只更新地址**，其余照旧（下面 else 分支干这件事）
            seed_changed
        }
    };
    if stale {
        // 换 seed 时**保留昵称与策略**：那 4 份（`StaticScenePlayerData`）在这一局里不变，
        // 而且比场景对象出现得早 —— 丢掉就会在「进对局那一拍」把 4 位玩家清空一次。
        let names = g.as_ref().map(|b| b.names.clone()).unwrap_or_default();
        // **上一局每座最后那条指令**带进来（挡换局开头的脏读数，见 `prev_skill`）
        let mut last: std::collections::BTreeMap<i32, (i32, String)> = Default::default();
        if let Some(old) = g.as_ref() {
            for ((r, i), (_, sk)) in &old.bands {
                if let Some(s) = sk {
                    let e = last.entry(*i).or_insert((0, String::new()));
                    if *r >= e.0 {
                        *e = (*r, s.clone());
                    }
                }
            }
        }
        let prev_skill: std::collections::BTreeMap<i32, String> =
            last.into_iter().map(|(i, (_, s))| (i, s)).collect();
        // 换局：抓包里上一局 / 还没开始记录时攒下的 323 一律作废（本局从空队列开始）
        crate::netsniff::clear_item_uses();
        *g = Some(RecBook {
            key,
            seed,
            names,
            prev_skill,
            ..Default::default()
        });
    } else if let Some(b) = g.as_mut() {
        if seed != 0 && b.seed == 0 {
            b.seed = seed;
        }
        // 场景对象重建 = 地址换了，但**还是同一局**：把新地址记下来，历史一点不动
        if key != 0 && b.key != key {
            b.key = key;
        }
    }
    g
}

/// 在这一遍的「指向某个字符串的槽」里找 `SceneGameData`（槽 = `modeId` 字段，对象 = 槽 − 0x10）。
/// 为什么用 `modeId` 当探针：`mode_` 前缀的字符串在堆里很少，而 `SceneGameData` 的 `modeId`
/// 一定以它开头；比「按形状硬扫对象」便宜得多，也不依赖出怪表（准备阶段就能命中）。
/// 准备阶段可能同时存在**好几份**（上一局的、空壳的），取 `bannedBonds` 条数最多的那份。
#[cfg(target_os = "windows")]
fn find_scene(
    h: w::Handle,
    hits: &[usize],
) -> Option<(usize, u64, LiveScene)> {
    use std::collections::HashMap;
    let mut classes: HashMap<u64, Option<String>> = HashMap::new();
    let mut best: Option<(usize, u64, LiveScene)> = None;
    for &p in hits.iter().take(400_000) {
        let Some(obj) = p.checked_sub(0x10) else { continue };
        let Some(cls) = w::rd_u64(h, obj) else { continue };
        let name = classes.entry(cls).or_insert_with(|| w::class_name(h, cls));
        if name.as_deref() != Some("SceneGameData") {
            continue;
        }
        let Some(sc) = read_scene(h, obj) else { continue };
        if sc.mode_id.is_none() && sc.banned_bonds.is_empty() {
            continue;
        }
        let better = match &best {
            None => true,
            Some((_, _, b)) => sc.banned_bonds.len() >= b.banned_bonds.len(),
        };
        if better {
            best = Some((obj, cls, sc));
        }
    }
    best
}

/// 这一份 `AutoChessDataCenter` 是不是**新一局**的信息（不是上一局留下的）。
///
/// 判据只认一条：**`forceEndTime@0x70` 必须是 0**（这一局还没开始计时）。
/// 为什么不再用「> now」：2026-11-25 03:25 实机（用户在「确认本局信息 / 备战 R1」那一屏、
/// 屏幕上是首领**矩兽**= `boss_17`）读到的是 `boss_12` / 上一局的 seed，而 `forceEndTime`
/// **正在走**（1795548384 = 当时 +40 s）。也就是说它是「上一局的内容 + 新一局的计时」的混合体，
/// 「还没过期」根本挡不住 —— 只有「计时还没启动」才说明这份内容是全新的。
///
/// 顺带记下实测结论：**那一屏的本局信息其实在 `SceneGameData` 里**（同一次扫描读到
/// `boss_17` / `boss_14` / seed -581238192 / 10 条禁用盟约，与屏幕逐条对得上），
/// 所以 DataCenter 只是「场景对象还没建出来」时的最后兜底，宁可不显示也不要拿上一局的凑。
#[cfg(target_os = "windows")]
fn center_fresh(h: w::Handle, obj: usize) -> bool {
    w::rd_i64(h, obj + 0x70).unwrap_or(0) == 0
}

/// 从 `AutoChessDataCenter` 读本局信息（ADR-0055）。
///
/// dump（TypeDefIndex 11586）：
/// ```csharp
/// string actId@0x10  ...  int selfPlayerIndex@0x30  ...  int currentRound@0x38
/// string modeId@0x50  List<string> bannedBonds@0x58  string bossId@0x60
/// string hiddenBossId@0x68  long forceEndTime@0x70  ...  int stageRandomSeed@0x98
/// ```
/// 它和 `SceneGameData` 是**同一批字段的不同宿主** —— 进对局前 `SceneGameData` 还没建出来，
/// 但「确认本局信息 / 选策略」这一屏已经把它显示在屏幕上了，数据必然已经在这个单例里。
#[cfg(target_os = "windows")]
fn read_center_scene(h: w::Handle, obj: usize) -> Option<LiveScene> {
    let mode_id = read_str(h, w::rd_u64(h, obj + 0x50).unwrap_or(0));
    // `mode_*` 是硬判据：这一路唯一的锚点就是「+0x50 指向一个 mode_ 字符串」，
    // 读出来不是 mode 前缀就说明这个候选不是 DataCenter（宁可空着，不许猜）
    if !mode_id.as_deref().is_some_and(|s| s.starts_with("mode_")) {
        return None;
    }
    let banned: Vec<String> = list_items(h, w::rd_u64(h, obj + 0x58).unwrap_or(0), 64)
        .into_iter()
        .filter_map(|s| read_str(h, s))
        .collect();
    Some(LiveScene {
        mode_id,
        boss_id: read_str(h, w::rd_u64(h, obj + 0x60).unwrap_or(0)),
        hidden_boss_id: read_str(h, w::rd_u64(h, obj + 0x68).unwrap_or(0)),
        stage_seed: w::rd_i32(h, obj + 0x98).unwrap_or(0),
        self_index: w::rd_i32(h, obj + 0x30).unwrap_or(0),
        banned_bonds: banned,
        addr: format!("0x{obj:X}"),
    })
}

/// 找 `AutoChessDataCenter` 实例（ADR-0055）。
///
/// 判据：某个 8 字节槽指向 `mode_*` 字符串、它正好是某个对象 `+0x50`，且那对象的类名是
/// `AutoChessDataCenter` —— 和 `find_scene` 同一种套路，只是锚点偏移不同（0x10 vs 0x50）。
#[cfg(target_os = "windows")]
fn find_data_center(
    h: w::Handle,
    hits: &[usize],
    require_fresh: bool,
) -> Option<(usize, u64, LiveScene)> {
    use std::collections::HashMap;
    let mut classes: HashMap<u64, Option<String>> = HashMap::new();
    let mut best: Option<(usize, u64, LiveScene)> = None;
    // `modeId` 的偏移在客户端里挪过（ADR-0055 记的是 `+0x50`）：锚点法固定用 0x50 时，
    // 换个客户端 / 换个模式就一条都命中不了（2026-12-07 08:0x 那局整局 `center=false`）。
    // 这里把邻近几格都试一遍，靠类名 + `read_center_scene` 收口。
    const MODE_OFFS: [usize; 6] = [0x50, 0x48, 0x58, 0x60, 0x40, 0x68];
    for &p in hits.iter().take(400_000) {
        for off in MODE_OFFS {
            let Some(obj) = p.checked_sub(off) else { continue };
            let Some(cls) = w::rd_u64(h, obj) else { continue };
            let name = classes.entry(cls).or_insert_with(|| w::class_name(h, cls));
            if name.as_deref() != Some("AutoChessDataCenter") {
                continue;
            }
            // **新鲜度优先**：上一局留下的那一份字段一样全、盟约一样多，按「盟约最多」挑必然挑到它，
            // 然后再被外面那道 fresh 过滤掉 —— 结果就是「明明有新数据却读不到」（2026-11-25 02:49 实机）。
            // `require_fresh = false` 的调用方（扫堆时缓存地址 / 临时诊断）要的是「对象在不在」，
            // 新鲜度由使用处再判（`poll` 的 scene 兜底就带 `center_fresh`）。
            if require_fresh && !center_fresh(h, obj) {
                continue;
            }
            let Some(sc) = read_center_scene(h, obj) else { continue };
            // 同类里再按「禁用盟约最多」挑（数据填得最全的一份）
            let better = match &best {
                None => true,
                Some((_, _, b)) => sc.banned_bonds.len() >= b.banned_bonds.len(),
            };
            if better {
                best = Some((obj, cls, sc));
            }
        }
    }
    best
}
/// **`AutoChessDataCenter` 的兜底找法**：锚点（`mode_*` 串）那条路没命中时，直接按**对象头**找实例。
///
/// 为什么需要它：`find_data_center` 要求对象 `+0x50` 挂着 `mode_*` 字符串 —— 换个模式（比如
/// 本局 `modeId` 不是 `mode_multi_abyss` 那种写法）就一条锚点都没有，`center=false`，于是
/// 首领伤害 / 每名干员输出 / `[probe]` 全部跟着瞎掉（2026-12-07 08:0x 那局：整整一局
/// `center=false`，输出卡只在头两回合出现过）。按类名找不依赖任何锚点。
///
/// 代价是扫一遍堆（并行读，几秒）；只在「锚点法失败 + 上一轮那份也没了」时兜底，不是每拍都跑。
#[cfg(target_os = "windows")]
fn find_center_by_class(
    h: w::Handle,
    all: &[(usize, usize)],
    anchor: u64,
) -> Option<(usize, u64, LiveScene)> {
    if anchor == 0 {
        return None;
    }
    let (lo, hi) = (
        anchor.saturating_sub(0x2000_0000),
        anchor.saturating_add(0x2000_0000),
    );
    let (cands, _) = find_instances_by_class(h, all, lo, hi, "AutoChessDataCenter", 8);
    let mut best: Option<(usize, u64, LiveScene)> = None;
    for (va, cls) in cands {
        let Some(sc) = read_center_scene(h, va) else { continue };
        // 同类里按「禁用盟约最多」挑（数据填得最全的一份），与 `find_data_center` 同一口径
        let better = match &best {
            None => true,
            Some((_, _, b)) => sc.banned_bonds.len() >= b.banned_bonds.len(),
        };
        if better {
            best = Some((va, cls, sc));
        }
    }
    best
}

// ---------------------------------------------------------------------------
// 扫堆：**并行**读 + **区域提示**
//
// 两件事都是为了把「进新一局要扫 8 s」压下去：
//   ① 并行：`ReadProcessMemory` 的开销主要在内核拷贝，多线程读同一个进程能叠上去
//      （我们的循环本身很轻，单线程时大部分时间在等拷贝）；
//   ② 区域提示：上次扫到对象的区段记下来，下次**先只扫那几个区段**（通常几 MB），
//      命中就完事，没命中再退回全量。`enemy_` 字符串对象是全局资源、跨局不变，
//      连它一起缓存下来 —— 那样重扫连「找字符串」那一遍都省了。
// ---------------------------------------------------------------------------

/// `HANDLE` 是裸指针，默认不 `Send`；这里显式声明「多线程读同一个进程句柄是安全的」——
/// `ReadProcessMemory` 本身是线程安全的只读调用。
#[cfg(target_os = "windows")]
struct SendHandle(w::Handle);
#[cfg(target_os = "windows")]
unsafe impl Send for SendHandle {}
#[cfg(target_os = "windows")]
unsafe impl Sync for SendHandle {}

/// 并行度：4 是本机实测的折中（再多，拷贝带宽就饱和了，反而抢 OCR / 游戏的 CPU）。
/// 可以用环境变量 `ROUNDS_SCAN_THREADS` 覆盖（探针量「1 线程 vs 4 线程」用）。
#[cfg(target_os = "windows")]
const SCAN_THREADS: usize = 4;

#[cfg(target_os = "windows")]
fn scan_threads() -> usize {
    std::env::var("ROUNDS_SCAN_THREADS")
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|n| (1..=8).contains(n))
        .unwrap_or(SCAN_THREADS)
}

/// 把区段列表切给 `SCAN_THREADS` 个线程，各自的返回值拼起来。
///
/// 切法按**字节**，不按区段个数（ADR-0137）：这一版客户端的私有堆里，几个 GB 级区段和成百上千个
/// 几十 KB 的区段混在一起，按个数切会让某个线程分到「4 个 800 MB 段」、另外三个只分到零碎 ——
/// 一趟扫的耗时变成「最慢那个线程」的耗时。这里先把区段按目标字节数切成片，再顺序装桶，
/// 每桶≈总量/线程数；区段被切开不影响调用方（它们只按 `(地址, 长度)` 读）。
#[cfg(target_os = "windows")]
fn for_each_chunk<T, F>(handle: w::Handle, regions: &[(usize, usize)], f: F) -> Vec<T>
where
    T: Send,
    F: Fn(w::Handle, &[(usize, usize)]) -> Vec<T> + Sync,
{
    if regions.is_empty() {
        return Vec::new();
    }
    let n = scan_threads().min(regions.len()).max(1);
    let total: usize = regions.iter().map(|(_, s)| *s).sum();
    // 每线程的目标字节数；总量为 0 时退化成「一个桶」
    let target = (total / n).max(1);
    let mut parts: Vec<Vec<(usize, usize)>> = vec![Vec::new(); n];
    let mut idx = 0usize;
    let mut used = 0usize;
    for &(base, size) in regions {
        let mut off = 0usize;
        while off < size {
            // 只切到「这一桶还差多少」，不整段搬：一个 800 MB 的段会被切成几片分给几个线程
            let take = target.saturating_sub(used).max(1).min(size - off);
            parts[idx].push((base + off, take));
            used += take;
            off += take;
            if used >= target && idx + 1 < n {
                idx += 1;
                used = 0;
            }
        }
    }
    let h = SendHandle(handle);
    std::thread::scope(|s| {
        let mut joins = Vec::with_capacity(n);
        for part in parts {
            if part.is_empty() {
                continue;
            }
            let f = &f;
            let h = &h;
            joins.push(s.spawn(move || f(h.0, &part)));
        }
        let mut out = Vec::new();
        for j in joins {
            if let Ok(mut v) = j.join() {
                out.append(&mut v);
            }
        }
        out
    })
}

/// ① 堆里所有 `enemy_` 字面量 → String 对象首址（`String` 的字符数据在对象 `+20`）。
#[cfg(target_os = "windows")]
fn strings_in(handle: w::Handle, part: &[(usize, usize)]) -> Vec<u64> {
    let mut buf = vec![0u8; CHUNK];
    let mut out = Vec::new();
    for &(base, size) in part {
        let mut off = 0usize;
        while off < size {
            let n = CHUNK.min(size - off);
            let Some(got) = w::read(handle, base + off, &mut buf[..n]) else {
                off += n;
                continue;
            };
            let mut i = 0usize;
            while i < got {
                let enemy = i + 12 <= got && buf[i] == b'e' && buf[i..i + 12] == NEEDLE[..];
                let mode = i + 10 <= got && buf[i] == b'm' && buf[i..i + 10] == MODE_NEEDLE[..];
                // 策略（`band_*`）：锚点给「玩家静态数据」用，和出怪表 / 场景数据同一遍读（ADR-0047）
                let band = i + 10 <= got && buf[i] == b'b' && buf[i..i + 10] == BAND_NEEDLE[..];
                if enemy || mode || band {
                    let va = (base + off + i) as u64;
                    if va > STR_HEADER {
                        out.push(va - STR_HEADER);
                    }
                    i += if enemy {
                        12
                    } else {
                        10
                    };
                } else {
                    i += 1;
                }
            }
            off += n;
        }
    }
    out
}

/// 一遍扫出来的三类候选（ADR-0137）。
///
/// 为什么合成一遍：这三类判据**作用在同一个 8 字节槽上**，谁也不依赖谁的结果 ——
/// 以前为了「先拿到字符串集合 / 先拿到表类指针」，把同一段堆读了三遍（字符串一遍、命中一遍、
/// 状态一遍、记录板再一遍）。合成一遍之后，一趟全量扫从「读 3~4 遍堆」变成「读 1 遍」。
#[cfg(target_os = "windows")]
#[derive(Default)]
struct Probes {
    /// 值恰好等于某个 String 对象首址的槽（候选 `enemyKey` 字段地址）
    hits: Vec<usize>,
    /// 像 `AutoChessBattleSceneStatus` 的对象 `(首址, 类指针)`
    status: Vec<(usize, u64)>,
    /// **和链上阶段头对得上**的状态候选（`state` / `round` / `forceEndTs` 全对上）。
    ///
    /// 单列一份、**不设上限**：这一批天然只有个位数（同一拍客户端就那么一两份），
    /// 而 `status` 那批在高压下能撞到 100,000/线程 的上限（ADR-0246）—— 真正那份排在后面就会被截掉
    /// （2026-12-10 那局：`状态=62003 状态名=0`，整局读不到层数）。
    status_chain: Vec<(usize, u64)>,
    /// **类指针就是本进程那个状态类**的候选（ADR-0149）。
    ///
    /// 单列一份、**不设普通候选的上限**：类指针在一个进程里稳定，同一拍这类对象只有个位数；
    /// 普通候选被两万条截掉时，这一批照样能把它带回来（2026-12-10 03:0x 那局）。
    status_exact: Vec<(usize, u64)>,
    /// `AutoChessBattleSceneChangeStatusDn`（302）实例（ADR-0152）：每局 1~2 个，
    /// `+0x18` 就是当前那份 status。
    proto: Vec<(usize, u64)>,
    /// `AutoChessBattleSceneAllStateSyncDn`（300）实例：`+0x18`（结构体）`+0x48` 是初始那份 status。
    allstate: Vec<(usize, u64)>,
    /// 「玩家运行时」候选 `(首址, 类指针)`（`RunTimeScenePlayerData` 形状）
    runtime: Vec<(usize, u64)>,
    /// 「自战回合状态」候选 `(首址, 类指针)`（`SelfBattleRoundStatus` 形状）
    selfb: Vec<(usize, u64)>,
    /// 这一遍实际读到的字节数（`[scan]` 行的 MB 用它，比「区段总长」准）
    bytes: u64,
    /// 这一遍从「第一条命中」反推出的类指针（0 = 没反推出来）。
    /// 调用方还不知道锚点时用它，下一趟就不用再反推（ADR-0137）。
    anchor: u64,
}

#[cfg(target_os = "windows")]
impl Probes {
    fn merge(&mut self, mut o: Probes) {
        if self.anchor == 0 {
            self.anchor = o.anchor;
        }
        self.hits.append(&mut o.hits);
        self.status.append(&mut o.status);
        self.status_chain.append(&mut o.status_chain);
        self.status_exact.append(&mut o.status_exact);
        self.proto.append(&mut o.proto);
        self.allstate.append(&mut o.allstate);
        self.runtime.append(&mut o.runtime);
        self.selfb.append(&mut o.selfb);
        self.bytes += o.bytes;
    }
}

/// 只要「命中字符串对象的槽」时的薄壳（探针里那几处按名字 / 按内容普查用）。
///
/// 走的是 `probes_in` 的同一遍读：`meta_lo=0, meta_hi=0` 让状态 / 记录板那两条判据恒假
/// （类指针不可能是 0），所以不会多算。
#[cfg(target_os = "windows")]
fn hits_in(
    handle: w::Handle,
    part: &[(usize, usize)],
    strings: &std::collections::HashSet<u64>,
    lo: u64,
    hi: u64,
) -> Vec<usize> {
    probes_in(handle, part, strings, lo, hi, 0, 0, None, 0, 0, 0).hits
}

///   · 类指针落在元数据邻域（同类对象集中在一片）；
///   · `u64@+0x18` **恰好是 round**（1~15）—— 同时锁住 `int round` 后面的 4 字节 padding 为 0；
///   · `forceEndTs` 是合理区间里的 Unix 时间戳，**允许 0**（R1 开打前服务端还没写；
///     0 的那份在选型时要求与链上阶段头一致，见 `matches_chain_loose`，ADR-0076）；
///   · `+0x08`（il2cpp 的 monitor）为 0。
#[cfg(target_os = "windows")]
fn status_shape_at(buf: &[u8], p: usize) -> bool {
    // 调用方保证 `p + 0x40 <= buf.len()`（`probes_in` 的循环条件）
    let rq = u64::from_le_bytes(buf[p + 0x18..p + 0x20].try_into().unwrap());
    if !(1..=15).contains(&rq) {
        return false;
    }
    let monitor = u64::from_le_bytes(buf[p + 0x08..p + 0x10].try_into().unwrap());
    let state = i32::from_le_bytes(buf[p + 0x14..p + 0x18].try_into().unwrap());
    let ts = i64::from_le_bytes(buf[p + 0x20..p + 0x28].try_into().unwrap());
    monitor == 0 && (0..=110).contains(&state) && ts_plausible(ts)
}

/// 「记录板那两类对象」的形状判据：返回 `true` = 像 `RunTimeScenePlayerData`，
/// `Some(true)`/`Some(false)` 太绕，所以拆成两个布尔。
///
/// 判据里的每一格都是实机对出来的（ADR-0047 / ADR-0048）：序号 1..=4、生命 0..=99、
/// 商店等级 0..=12、金币 0..=999、容量 1..=30、`pbd` 要么 0 要么是个指针。
#[cfg(target_os = "windows")]
fn runtime_shape_at(buf: &[u8], p: usize) -> bool {
    let idx = i32::from_le_bytes(buf[p + 0x10..p + 0x14].try_into().unwrap());
    let hp = i32::from_le_bytes(buf[p + 0x14..p + 0x18].try_into().unwrap());
    let fin_lv = u64::from_le_bytes(buf[p + 0x18..p + 0x20].try_into().unwrap());
    let coin = i32::from_le_bytes(buf[p + 0x20..p + 0x24].try_into().unwrap());
    let cap = i32::from_le_bytes(buf[p + 0x24..p + 0x28].try_into().unwrap());
    let state = i32::from_le_bytes(buf[p + 0x28..p + 0x2c].try_into().unwrap());
    let conn = i32::from_le_bytes(buf[p + 0x2c..p + 0x30].try_into().unwrap());
    let pbd = u64::from_le_bytes(buf[p + 0x30..p + 0x38].try_into().unwrap());
    let finish = (fin_lv & 0xFFFF_FFFF) as u32;
    let shop_lv = (fin_lv >> 32) as i32;
    (1..=4).contains(&idx)
        && (0..=99).contains(&hp)
        && finish <= 1
        && (0..=12).contains(&shop_lv)
        && (0..=999).contains(&coin)
        && (1..=30).contains(&cap)
        && (0..=12).contains(&state)
        && (0..=1).contains(&conn)
        && (pbd == 0 || (0x1_0000..0x8000_0000_0000).contains(&pbd))
}

/// 「自战回合状态」的形状判据（`SelfBattleRoundStatus`，ADR-0048）。
///
/// 三个 List：`enemyEscapedInstIds@0x18` / `enemyEscapedTokenInstIds@0x20` /
/// `enemyKilledInfos@0x28`（⚠️ `+0x30` 是 `enemyKilledCnt`，别拿它当指针）。
/// 要求至少一个 List 指针非 0：`total=1` 这种巧合在堆里有一万多个，光看计数混进来没意义。
#[cfg(target_os = "windows")]
fn self_battle_shape_at(buf: &[u8], p: usize) -> bool {
    let total = i32::from_le_bytes(buf[p + 0x10..p + 0x14].try_into().unwrap());
    let killed = i32::from_le_bytes(buf[p + 0x30..p + 0x34].try_into().unwrap());
    let escaped = i32::from_le_bytes(buf[p + 0x34..p + 0x38].try_into().unwrap());
    let l1 = u64::from_le_bytes(buf[p + 0x18..p + 0x20].try_into().unwrap());
    let l2 = u64::from_le_bytes(buf[p + 0x20..p + 0x28].try_into().unwrap());
    let l3 = u64::from_le_bytes(buf[p + 0x28..p + 0x30].try_into().unwrap());
    let ok_list = |v: u64| v == 0 || (0x1_0000..0x8000_0000_0000).contains(&v);
    (1..=3000).contains(&total)
        && (0..=3000).contains(&killed)
        && (0..=3000).contains(&escaped)
        && killed + escaped <= total
        && (l1 != 0 || l2 != 0 || l3 != 0)
        && ok_list(l1)
        && ok_list(l2)
        && ok_list(l3)
}

/// 状态对象身上**两个 List 指针**（`+0x28` 玩家们 / `+0x30` 敌人）像不像样。
///
/// 这一步不加任何读堆开销（数据已经在缓冲区里），却是把「形状像」的几十万个候选砍到几百个的
/// 关键：`scan_scope` 后面本来就要 `list_size(players_lp)` / `list_size(enemies_lp)` 两个都不为
/// `None` 才认，所以这里先做「像不像指针」的粗筛不改变判定，只是把垃圾提前扔掉
/// （ADR-0137 §6.5：不加这一步时候选顶到 20000/线程的上限，真正那份被截断在后半段）。
#[cfg(target_os = "windows")]
fn status_lists_plausible(buf: &[u8], p: usize) -> bool {
    let ok = |o: usize| {
        let v = u64::from_le_bytes(buf[p + o..p + o + 8].try_into().unwrap());
        v >= 0x1_0000 && v <= 0x8000_0000_0000 && v & 7 == 0
    };
    ok(0x28) && ok(0x30)
}

/// 这一槽的「状态对象」跟**链上阶段头**对得上吗（`state` / `round` / `forceEndTs`）。
///
/// `head` = `(state, round, forceEndTs)`，来自对局根对象那条链（`read_chain_head`）。
/// `forceEndTs` 允许 0（R1 开打前服务端还没写，ADR-0076）或 ±2 s（客户端滞后一拍）。
/// 判据只在**已经在缓冲区里**的那 0x40 字节上做，不额外读堆。
#[cfg(target_os = "windows")]
fn status_chain_match(buf: &[u8], p: usize, head: (i32, i32, i64)) -> bool {
    let (hs, hr, hf) = head;
    let round = u64::from_le_bytes(buf[p + 0x18..p + 0x20].try_into().unwrap());
    if round != hr as u64 {
        return false;
    }
    let state = i32::from_le_bytes(buf[p + 0x14..p + 0x18].try_into().unwrap());
    if state != hs {
        return false;
    }
    let ts = i64::from_le_bytes(buf[p + 0x20..p + 0x28].try_into().unwrap());
    ts == 0 || (ts - hf).abs() <= 2
}

/// 状态候选分到哪个桶（ADR-0149）：**类指针命中** / 链上对得上 / 普通形状候选。
#[cfg(any(target_os = "windows", test))]
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum StatusBucket {
    /// 首字 == 本进程的状态类指针：不设上限，选型最先取（ADR-0149）
    Exact,
    /// 与链上阶段头对得上：不设普通候选上限（ADR-0148）
    Chain,
    /// 普通形状候选：100,000/线程（ADR-0246 从 20,000 放宽；只作兜底）
    Plain,
    /// 三个桶都满了 / 不匹配：丢掉
    Drop,
}

/// 候选桶的选择规则（纯函数，单测直接对拍）。
///
/// 顺序是「类指针 → 链上 → 普通」：类指针不依赖链上阶段头，所以客户端状态滞后一拍
/// （对象 `state=2`、链上 `state=3`）时它仍然收得进来 —— 这正是 ADR-0148 漏掉的那一类。
#[cfg(any(target_os = "windows", test))]
fn status_bucket(
    v: u64,
    status_class: u64,
    chain_ok: bool,
    exact_n: usize,
    chain_n: usize,
    plain_n: usize,
) -> StatusBucket {
    const EXACT_CAP: usize = 4096;
    const CHAIN_CAP: usize = 4096;
    // 普通形状候选的兜底。20,000/线程 在高压实测里会被打满（`状态=20000`），
    // 而真身排在截断线之后时，这一趟就选不出状态对象（输出 / 出怪一起空）。
    // 放宽到 100,000/线程：多出的只是几 MB 的 Vec，换掉的是整局读不到状态的风险。
    const PLAIN_CAP: usize = 100_000;
    if status_class != 0 && v == status_class && exact_n < EXACT_CAP {
        return StatusBucket::Exact;
    }
    if chain_ok && chain_n < CHAIN_CAP {
        return StatusBucket::Chain;
    }
    if plain_n < PLAIN_CAP {
        return StatusBucket::Plain;
    }
    StatusBucket::Drop
}

/// 一次扫描只带回状态对象时，还要不要再全量找一遍场景 / DataCenter。
///
/// 原来的条件要求「这一局以前见过强身份」（`had_strong`）。但 HUD 中途接入、或上一轮扫描
/// 没走完就只剩状态对象时，`had_strong` 仍是 `false`：只拿到状态就被采用，缺的 DataCenter
/// 再也没有重扫来补 —— 状态 / 回合在，输出却整场读不到（`view=0 self=0 shown=0`）。
/// 所以没见过强身份时也要试：只要状态在而 DataCenter 不在，就清提示全量找几次；
/// 从没见过强身份的「准备阶段只有 DataCenter」不会命中这一条（没有状态）。
#[cfg(any(target_os = "windows", test))]
fn should_retry_weak_scan(
    had_strong: bool,
    strong: bool,
    has_status: bool,
    has_center: bool,
    weak_scans: u32,
) -> bool {
    !strong && weak_scans < 3 && (had_strong || (has_status && !has_center))
}

/// **一遍扫**：读一遍堆，同时收三类候选（ADR-0137）。
///
/// `hit_lo..=hit_hi` 是字符串对象的地址区间（先做区间筛，绝大多数槽是小整数，不进哈希）；
/// `meta_lo..=meta_hi` 是 il2cpp 类指针的元数据邻域（状态 / 记录板两类都按它先粗筛）。
#[cfg(target_os = "windows")]
fn probes_in(
    handle: w::Handle,
    part: &[(usize, usize)],
    strings: &std::collections::HashSet<u64>,
    hit_lo: u64,
    hit_hi: u64,
    meta_lo: u64,
    meta_hi: u64,
    // 上一拍认到的「链上阶段头」：和它对得上的状态候选**单独收、不设上限**（ADR-0148）
    chain: Option<(i32, i32, i64)>,
    // 本进程认到的状态类指针（0 = 还不知道）：首字等于它的候选**单独收、不设上限**（ADR-0149）
    status_class: u64,
    // 302 / 300 协议对象的类指针（0 = 还不知道）：首字等于它的槽单独收（ADR-0152）
    proto_class: u64,
    allstate_class: u64,
) -> Probes {
    use std::collections::HashMap;
    let mut buf = vec![0u8; CHUNK];
    let mut out = Probes::default();
    // 锚点未知（0,0）= 这一遍先从命中里反推一个类指针，再拿它圈元数据邻域。
    // 为什么可以反推：命中槽是 `enemyKey` 字段，减掉 `KEY_OFF` 就是行对象首址，
    // 首字就是那个类的 `Il2CppClass*` —— 它属于本局对象，比「随便一个字符串的类」可靠。
    let mut meta = (meta_lo, meta_hi);
    let mut unknown_meta = meta_lo == 0 && meta_hi == 0;
    // 按类指针收，每类最多 8 个：形状也像的对象有几百上千个，全带回去没意义（`pick_*` 还要按类名收口）
    let mut runtime: HashMap<u64, Vec<usize>> = HashMap::new();
    let mut selfb: HashMap<u64, Vec<usize>> = HashMap::new();
    for &(base, size) in part {
        let mut off = 0usize;
        // 留 0x40 的尾巴：三类判据最长看到 `+0x38..+0x40`
        while off + 0x40 <= size {
            let n = (CHUNK.min(size - off)) & !7;
            if n == 0 {
                break;
            }
            let Some(got) = w::read(handle, base + off, &mut buf[..n]) else {
                off += n;
                continue;
            };
            out.bytes += got as u64;
            let got = got & !7;
            let mut p = 0usize;
            while p + 0x40 <= got {
                let v = u64::from_le_bytes(buf[p..p + 8].try_into().unwrap());
                // ① 命中字符串对象的槽（候选出怪行）
                if v >= hit_lo && v <= hit_hi && strings.contains(&v) {
                    let ptr_va = base + off + p;
                    if ptr_va as u64 > KEY_OFF {
                        out.hits.push(ptr_va);
                        if unknown_meta {
                            if let Some(cls) = w::rd_u64(handle, ptr_va - KEY_OFF as usize) {
                                // **必须验类名**：命中槽只是「值等于某个字符串地址」，
                                // 它所在的对象未必真是出怪行（2026-12-09 02:39 那局反推出
                                // `0x1008040201008040` 这种 ASCII 垃圾，锚点一错，
                                // 整趟扫的状态判据全落在别的元数据片上）。
                                let named = cls != 0
                                    && cls & 7 == 0
                                    && w::class_name(handle, cls).is_some();
                                if named {
                                    meta = (
                                        cls.saturating_sub(0x2000_0000),
                                        cls.saturating_add(0x2000_0000),
                                    );
                                    out.anchor = cls;
                                    unknown_meta = false;
                                }
                            }
                        }
                    }
                }
                // ②-1 **战场状态：不按类指针范围预筛**（ADR-0137 §6.4）。
                //
                // 形状判据的第一步是「`u64@+0x18` 恰好等于 1..=15」——这等于要求 `int round`
                // 后面 4 字节 padding 全 0，本身极强，每槽只多一次 8 字节比较（数据已在缓冲区里）。
                // 反过来，「先用类指针范围预筛」一旦锚点落在别的元数据片上，整局的状态对象都会被
                // 排除在外 —— 2026-12-09 两局各中一次（`状态=4~37` 且选不出来 / 整局 status_addr=false）。
                // 堆里绝大多数槽根本过不了第一关，所以放开来算的代价是每槽几次整数比较。
                if status_shape_at(&buf, p) && status_lists_plausible(&buf, p) {
                    let va = base + off + p;
                    // 类指针只做「像不像个指针」的粗筛：垃圾值不进类名缓存（否则每趟几千次读类名）
                    if v >= 0x1_0000 && v <= 0x8000_0000_0000 && v & 7 == 0 {
                        let chain_ok = chain.is_some_and(|h| status_chain_match(&buf, p, h));
                        match status_bucket(
                            v,
                            status_class,
                            chain_ok,
                            out.status_exact.len(),
                            out.status_chain.len(),
                            out.status.len(),
                        ) {
                            // 类指针命中：不设上限（同一拍这类对象只有个位数）
                            StatusBucket::Exact => out.status_exact.push((va, v)),
                            // 与链上阶段头对得上：不设上限（ADR-0148）
                            StatusBucket::Chain => out.status_chain.push((va, v)),
                            // 普通形状候选：100,000/线程（ADR-0246）
                            StatusBucket::Plain => out.status.push((va, v)),
                            StatusBucket::Drop => {}
                        }
                    }
                }
                // ②-3 协议对象（ADR-0152）：302/300 的实例每局只有 1~2 个，直接按类指针收；
                // 拿到协议对象就等于拿到了 status（`+0x18` / `+0x18+0x48`）。
                // `+0x08`（monitor）为 0 才像实例 —— 类指针在元数据里还有一堆类型引用，别收错。
                if proto_class != 0 && v == proto_class {
                    let monitor = u64::from_le_bytes(buf[p + 8..p + 16].try_into().unwrap());
                    if monitor == 0 && out.proto.len() < 256 {
                        out.proto.push((base + off + p, v));
                    }
                }
                if allstate_class != 0 && v == allstate_class {
                    let monitor = u64::from_le_bytes(buf[p + 8..p + 16].try_into().unwrap());
                    if monitor == 0 && out.allstate.len() < 256 {
                        out.allstate.push((base + off + p, v));
                    }
                }
                // ②-2 类指针邻域内的对象：玩家运行时 / 自战状态（记录板用，最好-effort）
                if v >= meta.0 && v <= meta.1 && v != 0 {
                    let monitor = u64::from_le_bytes(buf[p + 0x08..p + 0x10].try_into().unwrap());
                    if monitor == 0 {
                        let va = base + off + p;
                        if runtime_shape_at(&buf, p) {
                            let slot = runtime.entry(v).or_default();
                            if slot.len() < 8 {
                                slot.push(va);
                            }
                        }
                        if self_battle_shape_at(&buf, p) {
                            let slot = selfb.entry(v).or_default();
                            if slot.len() < 8 {
                                slot.push(va);
                            }
                        }
                    }
                }
                p += 8;
            }
            off += n;
        }
    }
    let flat = |m: HashMap<u64, Vec<usize>>| -> Vec<(usize, u64)> {
        let mut v: Vec<(usize, u64)> = Vec::new();
        for (cls, vas) in m {
            for va in vas {
                v.push((va, cls));
            }
        }
        v
    };
    out.runtime = flat(runtime);
    out.selfb = flat(selfb);
    out
}

/// 把一个对象的 `from..=to` 每 4 字节读成 `f32` 摊成一行（找「位姿 / 四元数 / FOV 到底在哪一格」用）。
///
/// 只在探针认不出布局时打一次：`0` 印成 `.`，其余 `%.3f`。三段连续的非零浮点 = 位置，
/// 四个平方和 ≈ 1 的浮点 = 四元数，20..90 之间的单独浮点 = FOV。
#[cfg(target_os = "windows")]
fn layout_line(h: w::Handle, base: usize, from: usize, to: usize) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    let mut off = from;
    while off <= to {
        let v = rd_f32(h, base + off).unwrap_or(f32::NAN);
        let _ = if v == 0.0 {
            write!(out, "+{off:#05x}=.")
        } else {
            write!(out, "+{off:#05x}={v:.3}")
        };
        let _ = write!(out, " ");
        off += 4;
    }
    out.trim_end().to_string()
}

/// 相机机位档位（`AutoChessCameraPlugin.m_positionType`）的最近一次读数（ADR-0081）。
///
/// `i32::MIN` = 还不知道（不在对局里 / 刚换局、地址已被回收）。
static CAM_POS_TYPE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(i32::MIN);

/// 相机位置（`m_cacheCameraPos`）的最近一次读数（ADR-0086）；`NaN` = 还不知道。
///
/// 位姿是**比档位更通用**的相位线索：档位是「这张地图自己的选项下标」（同一次准备·商店关，
/// m01 读到 1、m06 读到 2），而位姿在世界坐标里，同一张地图的同一相位是固定的 ——
/// 于是可以「教一次、记住」：用户手动指定相位时把这个位姿记下来，下次按最近位姿自动认。
static CAM_POS: std::sync::Mutex<[f32; 3]> = std::sync::Mutex::new([f32::NAN; 3]);

/// `m_option` 的缓存（ADR-0197 / ADR-0198）：探针换档 settle 时把整张表存进来。
/// 影子模式要按当前 `posType` 查这一档的 `(x, y, z, size)`；release 不填，命令返回 `None`。
static CAM_OPTIONS: std::sync::Mutex<Vec<(i32, [f32; 4])>> = std::sync::Mutex::new(Vec::new());

/// 最近一次读到的相机位置；`None` = 还不知道。
pub fn camera_pose() -> Option<[f32; 3]> {
    let v = *CAM_POS.lock().unwrap_or_else(|e| e.into_inner());
    if v.iter().all(|x| x.is_finite()) {
        Some(v)
    } else {
        None
    }
}

fn set_camera_pose(p: [f32; 3]) {
    *CAM_POS.lock().unwrap_or_else(|e| e.into_inner()) = p;
}

/// 解析投影的输入（ADR-0198 影子模式）：`pos` / `quat` / `fov` / 当前档 / 该档的 `m_option`。
///
/// 只读：覆盖层仍按旧标定画线，这一份只是拿来做「两套逐角对比」的日志。
#[derive(serde::Serialize)]
pub struct CameraProjectionState {
    pub pos: [f32; 3],
    pub quat: [f32; 4],
    pub fov: f32,
    pub pos_type: i32,
    pub option: Option<[f32; 4]>,
    /// 整张每档机位表（ADR-0194）：前端要按「同一视角家族的四个锚点」算场地根的候选位移。
    pub options: Vec<(i32, [f32; 4])>,
}

/// 当前这一拍能不能做解析投影（有完整位姿 + 每档机位表）。
pub fn camera_projection_state() -> Option<CameraProjectionState> {
    let pose = *CAM_LAST_POSE.lock().unwrap_or_else(|e| e.into_inner());
    if !pose.iter().all(|v| v.is_finite()) {
        return None;
    }
    let pos_type = CAM_POS_TYPE.load(Ordering::SeqCst);
    let options = CAM_OPTIONS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let option = options.iter().find(|(k, _)| *k == pos_type).map(|(_, v)| *v);
    Some(CameraProjectionState {
        pos: [pose[0], pose[1], pose[2]],
        quat: [pose[3], pose[4], pose[5], pose[6]],
        fov: pose[7],
        pos_type,
        option,
        options,
    })
}

fn clear_camera_pose() {
    *CAM_POS.lock().unwrap_or_else(|e| e.into_inner()) = [f32::NAN; 3];
}

/// 最近一次**成功**读到相机位姿的时刻（毫秒，`now_ms()` 同一时基）；`0` = 从没读到过。
///
/// 为什么需要它（ADR-0125）：`camera_pose()` 只说「值是多少」，不说「值有多新」。探针一旦丢掉
/// 缓存地址就要全量重扫（实测 16.5 s），这期间位姿停在上一拍、档位也停在上一拍 —— 2026-12-08
/// 04:12:30 / 04:12:36 两张截图正好落在这么一段窗口里，JSON 里两行 `posType` 都是 `1`、
/// `pose` 都是 `null`，看着像「档位一直没变」，其实那 20 s 探针根本没在读数。
static CAM_SEEN_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// 相机读数有多旧（毫秒）；`None` = 还没读到过。前端在 `> 3 s` 时不再拿位姿认相位。
pub fn camera_age_ms() -> Option<u64> {
    let seen = CAM_SEEN_MS.load(Ordering::SeqCst);
    if seen == 0 {
        return None;
    }
    Some(now_ms().saturating_sub(seen))
}

/// 现在是不是在对局里（`poll` 读到 `state 3~5` 时置位）。对局里没认到机位就等得短一些 ——
/// 位姿是唯一能自动认相位的东西，等 2 min 等于那两分钟覆盖层画的是错的（ADR-0127 §5）。
static CAM_IN_MATCH: AtomicBool = AtomicBool::new(false);

/// 进对局时催一次相机定位（ADR-0125）：把冷却清掉、退避归位，别让开局等上几分钟才认机位。
///
/// 只在「还没认到相机」时有用；5 s 内重复调用只算一次（`poll` 每拍的节流）。
pub fn camera_probe_poke() {
    if CAM_ADDR.load(Ordering::SeqCst) != 0 {
        return;
    }
    static LAST_POKE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let now = now_ms();
    if now.saturating_sub(LAST_POKE.load(Ordering::SeqCst)) < 5_000 {
        return;
    }
    LAST_POKE.store(now, Ordering::SeqCst);
    CAM_LAST_TRY_MS.store(0, Ordering::SeqCst);
    CAM_BACKOFF_MS.store(15_000, Ordering::SeqCst);
}

/// 相机对象地址（`CameraController` 实例）；`0` = 还没认出来。
static CAM_ADDR: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// 相机对象首字（`Il2CppClass*`）—— 用来验「这个地址还是那个相机」。
static CAM_CLASS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// 相机插件地址（`AutoChessCameraPlugin` 实例）。**换相机本体时它不变** —— 恢复靠它（ADR-0125）。
static CAM_PLUGIN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// 上一次「定位相机」的时刻（毫秒）；`0` = 还没试过。
static CAM_LAST_TRY_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// 定位失败后要等多久再试（毫秒）：15 s 起，每次失败翻倍，封顶 2 min；认到相机后回到 15 s。
///
/// 为什么需要退避：一次定位本身要 70~90 s（全量扫堆），比原来那条 15 s 冷却长得多 ——
/// 冷却形同虚设，于是「不在对局里」的时候探针会在扫堆上无限空转（2026-12-08 04:50~04:52
/// 实测 70 s 一轮、一轮接一轮）。退避 + 「进对局时催一次」（`camera_probe_poke`）两件一起做，
/// 才既有空闲期的安静、又不耽误开局。
static CAM_BACKOFF_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(15_000);
/// 上一次「深查」（全量找类）的时刻（毫秒）—— 比普通定位更贵，单独限流。
static CAM_LAST_DEEP_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// 连续几次「这个地址不像相机」才真的丢掉缓存地址。
///
/// 一次读失败不等于对象没了：`rd_u64` 偶发瞬失败，旧代码一失败就丢缓存 → 丢缓存 = 全量重扫
/// 16 s，正好把用户要的那几秒吃掉（ADR-0125）。
static CAM_MISSES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// 换档补间：变的那一拍挂起，1.1 s 后再记 `settled`
static CAM_PENDING: AtomicBool = AtomicBool::new(false);
static CAM_DUE_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// 上一次读到的 8 个浮点（位姿 3 + 四元数 4 + fov），用来判「位姿变了」。
static CAM_LAST_POSE: std::sync::Mutex<[f32; 8]> = std::sync::Mutex::new([f32::NAN; 8]);

/// 换游戏进程（或游戏关掉）时清相机缓存：地址全部作废，别拿上个进程的指针当数。
fn camera_probe_reset() {
    CAM_ADDR.store(0, Ordering::SeqCst);
    CAM_CLASS.store(0, Ordering::SeqCst);
    CAM_PLUGIN.store(0, Ordering::SeqCst);
    CAM_LAST_TRY_MS.store(0, Ordering::SeqCst);
    CAM_LAST_DEEP_MS.store(0, Ordering::SeqCst);
    CAM_BACKOFF_MS.store(15_000, Ordering::SeqCst);
    CAM_MISSES.store(0, Ordering::SeqCst);
    CAM_PENDING.store(false, Ordering::SeqCst);
    CAM_DUE_MS.store(0, Ordering::SeqCst);
    CAM_SEEN_MS.store(0, Ordering::SeqCst);
    *CAM_LAST_POSE.lock().unwrap_or_else(|e| e.into_inner()) = [f32::NAN; 8];
    CAM_OPTIONS.lock().unwrap_or_else(|e| e.into_inner()).clear();
    CAM_POS_TYPE.store(i32::MIN, Ordering::SeqCst);
    clear_camera_pose();
}

/// 从**插件**恢复相机本体：`插件@+0x18` → 相机，指纹是 `相机@+0xC8` 回指插件 + 四元数 + fov。
///
/// 这条路是 0 ms 的，而「丢地址 → 全量重扫」实测 16.5 s（ADR-0125）。插件在换相机本体时不变，
/// 所以凡是「相机对象被回收」的场合都应该先试它，试不成再重扫。
#[cfg(target_os = "windows")]
fn camera_from_plugin(h: w::Handle, plug: usize) -> Option<(usize, u64)> {
    if plug == 0 {
        return None;
    }
    let ca = w::rd_u64(h, plug + 0x18)? as usize;
    if ca == 0 {
        return None;
    }
    let ccls = w::rd_u64(h, ca)?;
    // 名字解析不出来不算反证（这一版客户端里类名串时有时无）；真伪交给回指 + 四元数 + fov
    if let Some(n) = w::class_name(h, ccls) {
        if n != "CameraController" {
            return None;
        }
    }
    if w::rd_u64(h, ca + 0xC8)? as usize != plug {
        return None;
    }
    let f = |o: usize| rd_f32(h, ca + o).unwrap_or(f32::NAN);
    let qn = {
        let (qx, qy, qz, qw) = (f(0xE4), f(0xE8), f(0xEC), f(0xF0));
        qx * qx + qy * qy + qz * qz + qw * qw
    };
    let fov = f(0xF4);
    if !(1.0..=170.0).contains(&fov) || !(0.5..=1.5).contains(&qn) {
        return None;
    }
    Some((ca, ccls))
}

/// 最近一次读到的相机机位档位；`None` = 不知道。
///
/// 为什么需要它：覆盖层要按「商店开 / 关」挑不同那份机位单应（ADR-0079），而商店开合**不在**
/// 服务端状态里 —— 只有相机自己的档位知道。
///
/// 取值口径来自独立探针 `.dev/memprobe plug`（2026-12-04 07:3x 实机，用户开关商店时录的）：
/// 准备阶段开关商店，这个整数在 **`1` ↔ `5`** 之间翻，位姿同步换档：
///   `1` → pos=(-22.00,-20.31,-10.26)
///   `5` → pos=(-21.50,-22.31,-11.76)
/// 哪边是「商店关」由两处对上：①旧版资料的 `PositionType.LEFT_PREPARE = 1`；
/// ②截图 `shot_prep_shop.png`（**没有**商店面板）当时的机位是 `(13.000,-20.310,-10.260)`
/// （`pose_now.txt` 同一分钟），与 `1` 那一档的 `(y,z)` 完全一致。
pub fn camera_position_type() -> Option<i32> {
    let v = CAM_POS_TYPE.load(Ordering::SeqCst);
    if v == i32::MIN {
        None
    } else {
        Some(v)
    }
}

/// 相机探针线程（ADR-0082）：**不依赖**「抓到 `300`」触发的那条内存扫描。
///
/// 以前探针挂在 `scan` / `poll` 里 —— 这两条都只有对局开始后才跑。后果就是用户 2026-12-04 遇到的：
/// 单人局没有 `300`，自动编排不启动，探针不跑，覆盖层的「商店开 / 关」两档永远分不出来
/// （`[route-test]` 里 `posType=-` 就是这么来的）。而为了验这个功能每次都得开联机，太贵。
///
/// 所以单起一条线程：自己按 pid 开句柄（`Proc` 的 `Drop` 负责关）、自己节流，
/// 与扫描 / 对局阶段彻底解耦。只读，不写游戏内存、不注入、不挂钩子。
/// **`PlayerData` 地址**（棋子图鉴的养成档位读它；0 = 还没认出来）。
///
/// 以前这条地址是奖杯探针在维护的（ADR-0164 / 0173）；奖杯改成按结算结论查表推之后（ADR-0206），
/// 只剩 `read_player_chess_tiers` 还在用这条定位链，缓存文件名也从 `trophy.txt` 换成 `playerdata.txt`。
#[cfg(target_os = "windows")]
static PLAYER_DATA_VA: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// `PlayerData` 地址的跨 HUD 重启缓存：`pid addr`。
#[cfg(target_os = "windows")]
const PLAYER_DATA_CACHE_FILE: &str = "playerdata.txt";

#[cfg(target_os = "windows")]
fn player_data_cache_path() -> Option<std::path::PathBuf> {
    crate::instance::paths().map(|p| p.dir.join(PLAYER_DATA_CACHE_FILE))
}

/// `PlayerData` 的形状自检：`+0x20 → PlayerDataModel`、`+0x140 → PlayerAutoChessPerm`。
///
/// 奖杯那套读法删了（ADR-0206），这里只留这两跳做「这个地址还是不是玩家数据」的判据。
#[cfg(target_os = "windows")]
fn player_data_ok(h: w::Handle, player: usize) -> bool {
    let Some(data) = w::rd_u64(h, player + 0x20).map(|v| v as usize) else {
        return false;
    };
    if data == 0
        || w::class_name(h, w::rd_u64(h, data).unwrap_or(0)).as_deref() != Some("PlayerDataModel")
    {
        return false;
    }
    let Some(perm) = w::rd_u64(h, data + 0x140).map(|v| v as usize) else {
        return false;
    };
    perm != 0
        && w::class_name(h, w::rd_u64(h, perm).unwrap_or(0)).as_deref()
            == Some("PlayerAutoChessPerm")
}

#[cfg(target_os = "windows")]
fn player_data_cache_load(h: w::Handle, pid: u32) -> Option<usize> {
    let path = player_data_cache_path()?;
    let s = std::fs::read_to_string(path).ok()?;
    let mut it = s.split_whitespace();
    let cached_pid: u32 = it.next()?.parse().ok()?;
    let va = usize::from_str_radix(it.next()?.trim_start_matches("0x"), 16).ok()?;
    if cached_pid != pid || va == 0 {
        return None;
    }
    if w::class_name(h, w::rd_u64(h, va)?).as_deref() != Some("PlayerData") {
        return None;
    }
    player_data_ok(h, va).then_some(va)
}

#[cfg(target_os = "windows")]
fn player_data_cache_save(pid: u32, va: usize) {
    if let Some(path) = player_data_cache_path() {
        let _ = std::fs::write(path, format!("{pid} {va:X}\n"));
    }
}

/// 读一个 il2cpp `String`（长度 `+0x10`，UTF-16 数据 `+0x14`）。
#[cfg(target_os = "windows")]
fn read_managed_string(h: w::Handle, s: usize) -> Option<String> {
    let n = w::rd_i32(h, s + 0x10)?;
    if !(0..=64).contains(&n) {
        return None;
    }
    let mut buf = vec![0u8; n as usize * 2];
    if w::read(h, s + 0x14, &mut buf)? < buf.len() {
        return None;
    }
    let units: Vec<u16> = buf
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    String::from_utf16(&units).ok()
}

/// 按类名找 `PlayerData` 实例：校验 `+0x20 → PlayerDataModel`、`+0x140 → PlayerAutoChessPerm`。
///
/// 用 `find_instances_by_class` 一遍堆扫（按对象首字落在元数据区段里分组、再对类名），
/// 不走「先按名字扫元数据、再扫一遍堆」的两趟 —— 后者在实机要 1~2 分钟。
#[cfg(target_os = "windows")]
fn locate_player_data(h: w::Handle, all: &[(usize, usize)]) -> Option<usize> {
    let meta = w::regions_module(h);
    let (lo, hi) = meta.iter().fold((usize::MAX, 0usize), |(lo, hi), (b, s)| {
        (lo.min(*b), hi.max(b + s))
    });
    if lo == usize::MAX {
        return None;
    }
    let (inst, _) = find_instances_by_class(h, all, lo as u64, hi as u64, "PlayerData", 8);
    for (va, _cls) in inst {
        if player_data_ok(h, va) {
            return Some(va);
        }
    }
    None
}

/// 读玩家 box 的干员养成档位：`PlayerData.m_charIdInstMap@0x30` → `charId → 0..3`。
///
/// 档位口径与 `AutoChessCultivateRelationData` 的四行表一致：
/// `cultivateNum = evolvePhase*1000 + level`，阈值 `1 / 1001 / 2001 / 2060`，
/// 分别落到 `无加成 / 精一1级 / 精二1级 / 精二60级`。
///
/// 只读；`PlayerData` 地址复用 `player_data_cache_load` / `locate_player_data`，不另扫一遍堆。
#[cfg(target_os = "windows")]
pub fn read_player_chess_tiers() -> Result<BTreeMap<String, i32>, String> {
    let pid = w::find_pid(GAME_EXE).ok_or_else(|| "没找到 Arknights.exe".to_string())?;
    let proc = w::open(pid).ok_or_else(|| "打不开游戏进程（要提权）".to_string())?;
    let h = proc.handle;

    let mut player = PLAYER_DATA_VA.load(Ordering::SeqCst);
    if player == 0 {
        if let Some(va) = player_data_cache_load(h, pid) {
            PLAYER_DATA_VA.store(va, Ordering::SeqCst);
            player = va;
        }
    }
    if player == 0 {
        let mut all = w::regions(h);
        all.extend_from_slice(&w::regions_module(h));
        let va = locate_player_data(h, &all).ok_or_else(|| {
            "没定位到 PlayerData（先等奖杯探针读完 / 进一次游戏）".to_string()
        })?;
        PLAYER_DATA_VA.store(va, Ordering::SeqCst);
        player_data_cache_save(pid, va);
        player = va;
    }
    if w::class_name(h, w::rd_u64(h, player).unwrap_or(0)).as_deref() != Some("PlayerData") {
        return Err("PlayerData 地址失效".to_string());
    }

    // .NET `Dictionary<string, PlayerCharacter>`：entries@+0x18，count@+0x20；
    // 数组长度@entries+0x18，条目从 entries+0x20 起、每 0x18 一条（key@+8、value@+0x10）。
    let dict = w::rd_u64(h, player + 0x30).unwrap_or(0) as usize;
    if dict < 0x1_0000 {
        return Err("m_charIdInstMap 为空".to_string());
    }
    let entries = w::rd_u64(h, dict + 0x18).unwrap_or(0) as usize;
    let count = w::rd_i32(h, dict + 0x20).unwrap_or(0).clamp(0, 4096) as usize;
    if entries < 0x1_0000 || count == 0 {
        return Err("m_charIdInstMap 的 entries/count 为空".to_string());
    }
    let alen = w::rd_i32(h, entries + 0x18).unwrap_or(0).clamp(0, 4096) as usize;
    let n = count.min(alen);
    let mut map = BTreeMap::new();
    for i in 0..n {
        let e = entries + 0x20 + i * 0x18;
        let (Some(k), Some(v)) = (w::rd_u64(h, e + 8), w::rd_u64(h, e + 0x10)) else {
            continue;
        };
        if k == 0 || v == 0 {
            continue;
        }
        let v = v as usize;
        if w::class_name(h, w::rd_u64(h, v).unwrap_or(0)).as_deref() != Some("PlayerCharacter") {
            continue;
        }
        let Some(char_id) = read_managed_string(h, k as usize) else {
            continue;
        };
        if !char_id.starts_with("char_") {
            continue;
        }
        let level = w::rd_i32(h, v + 0x20).unwrap_or(0);
        let phase = w::rd_i32(h, v + 0x28).unwrap_or(0);
        let tier = match phase {
            0 => 0,
            1 => 1,
            2 if level >= 60 => 3,
            2 => 2,
            _ => 0,
        };
        map.insert(char_id, tier);
    }
    if map.is_empty() {
        return Err("没读到 PlayerCharacter（字典布局可能变了）".to_string());
    }
    Ok(map)
}

#[cfg(target_os = "windows")]
pub fn spawn_camera_probe(app: tauri::AppHandle) {
    std::thread::spawn(move || {
        // 进程没变就复用同一个句柄（每秒重新 `OpenProcess` 也行，但没必要）
        let mut keep: Option<(u32, w::Proc)> = None;
        loop {
            // 250 ms 一拍：用户点「棋盘格」时读到的是**当前**档位/位姿。
            // 以前 1 s 一拍，开关商店后立刻点会读到上一拍的值（用户 2026-12-04：「自动定位有一些滞后」）。
            std::thread::sleep(std::time::Duration::from_millis(250));
            let Some(pid) = w::find_pid(GAME_EXE) else {
                keep = None;
                // 游戏没了 → 档位 / 地址全部作废（别让看板继续用上一局的机位）
                camera_probe_reset();
                continue;
            };
            if keep.as_ref().map(|(p, _)| *p) != Some(pid) {
                // 换了进程：上个进程的地址在新进程里毫无意义（读到的只会是别人的对象）。
                // 以前不清这些静态量，靠「首字对不上类指针」歪打正着；ADR-0125 起明着清。
                camera_probe_reset();
                keep = w::open(pid).map(|p| (pid, p));
            }
            let Some((_, proc)) = keep.as_ref() else {
                continue;
            };
            maybe_probe_camera(&app, proc.handle);
        }
    });
}

/// 相机探针：把 `CameraController` 的位姿 / FOV / 机位档位读出来（由 `spawn_camera_probe` 每秒驱动）。
///
/// 先用**类名**定位（`class_from_name` + `instances_of_any`），再沿
/// `AutoChessCameraPlugin@+0x18` 认相机本体；地址只认一次（缓存），之后**每次档位变化**写一行 ——
/// 准备 / 作战 / 首领战的机位差就是靠这几行对出来的。没命中时把「类名查到没有 / 实例几个」写出来，
/// 下一轮照着判断是类名不对还是实例没扫到，不用再猜。
#[cfg(target_os = "windows")]
fn maybe_probe_camera(app: &tauri::AppHandle, h: w::Handle) {
    // **不在对局里也定位**：`CameraController` 是全局单例（主菜单就有），让它在挂上进程后
    // 先认一次类名，就不用「必须打一局」才能验证定位对不对。
    //
    // **发行版也跑**（2026-12-04，ADR-0081）：覆盖层要按商店开 / 关挑机位单应，而那个档位
    // 只有相机插件上有 —— 没有这条链，准备阶段的两档就永远分不开。
    //
    // 驱动它的是 `spawn_camera_probe` 那条独立线程（ADR-0082），**不是**内存扫描 —— 单人局
    // 没有 `300`、或者 HUD 在对局中途启动时，扫描压根不会跑。
    //
    // 地址 / 插件 / 限流这些静态量已提到模块级（ADR-0125）：`camera_probe_reset` 换进程时要清，
    // 函数内的 `static` 外面碰不到。

    // ⓪ **先把档位读掉，再谈相机死活**（ADR-0125）。
    //
    // 档位挂在**插件**上（`plug+0x3C`），插件在换相机本体的过程中不变；而下面 ① 那条「地址
    // 没认出来 → 定位」是全量重扫，实测 16.5 s，这期间原来的代码**一次都不读档位** —— 于是
    // 用户在这段时间里截图，JSON 里 `posType` 是上一拍的旧值。2026-12-08 04:12:30 / 04:12:36
    // 两张图就是这样都写成了 `1`（商店关那份），其中一张其实是商店开。
    let plug_now = CAM_PLUGIN.load(Ordering::SeqCst);
    if plug_now != 0 {
        if let Some(pt) = w::rd_i32(h, plug_now + 0x3C) {
            CAM_POS_TYPE.store(pt, Ordering::SeqCst);
        }
    }

    // ① 地址还没认出来 → 定位一次
    //
    // **定位方式按类名，不按形状**：第一次实机（2026-12-03 19:3x）用形状筛，候选多到
    // 控制器 2,567,872 / 插件 2,013,187 个（类名直方图全是 `List\`1` / `Node` / `JProperty`），
    // 真正的 `CameraController` 一个都没命中 —— 形状筛在这类「字段全是引用」的对象上不收敛。
    // 改成两步（仓库里现成的，扫堆找状态对象时用的就是这套）：
    //   1. `class_from_name` = 在元数据里按名字串反查类指针；
    //   2. `instances_of_class` = 扫堆找「对象首字 == 类指针」的实例（精确 8 字节比较）。
    if CAM_ADDR.load(Ordering::SeqCst) == 0 {
        // **冷却 + 退避**：定位一次要「按名扫元数据 + 扫一遍堆」（实机 6~20 s，这版客户端
        // 实测 70~90 s）。等的时间从 15 s 起、每次失败翻倍（封顶 2 min），认到相机后回到 15 s。
        //
        // 以前这里还有一条「场景地址变了才重试」，可那个信号只有对局扫描跑起来才有 ——
        // 单人局没有 `300`、或 HUD 在对局中途启动时，它永远等不到，于是相机永远不定位
        // （用户 2026-12-04：「相机这个功能老是开联机测很费时间」）。ADR-0082 把探针挪到
        // 独立线程后，这里只需要「失败再试」；ADR-0125 又把固定 15 s 换成退避 ——
        // 固定冷却比一次定位还短，等于没有冷却，菜单页会一轮接一轮地扫。
        let now = now_ms();
        let last_try = CAM_LAST_TRY_MS.load(Ordering::SeqCst);
        // 对局里还没认到机位 → 最多等 30 s（一次定位本身 70~90 s，等 2 min 太久）
        let wait = if CAM_IN_MATCH.load(Ordering::SeqCst) {
            CAM_BACKOFF_MS.load(Ordering::SeqCst).min(30_000)
        } else {
            CAM_BACKOFF_MS.load(Ordering::SeqCst)
        };
        if last_try != 0 && now.saturating_sub(last_try) < wait {
            return;
        }
        CAM_LAST_TRY_MS.store(now, Ordering::SeqCst);
        let t0 = std::time::Instant::now();
        let heap = w::regions(h);
        // **类名串要在「私有堆 + 镜像」里一起找**（ADR-0084）。
        //
        // 只扫私有堆会撞上一种很难查的失败：类名能反查到 2~3 个，扫「首字 == 类指针」一个实例
        // 都没有 —— 因为真正的 `Il2CppClass` 挂在映射进来的 metadata 上，而它的名字串在
        // 那一格里，私有堆里那几个同名类只是复印件。2026-12-04 21:0x 的游戏进程就是这样，
        // 探针每 15 s 空转一次、`posType` 永远为空（上一个进程同样的客户端却一切正常）。
        let mut all: Vec<(usize, usize)> = heap.clone();
        all.extend_from_slice(&w::regions_module(h));
        // **从插件出发找相机本体**（2026-12-03 22:4x 用独立探针 `.dev/memprobe` 实测）。
        //
        // 按名字反查 `CameraController` 只得到 **一个** 类指针，而扫「首字 == 类指针」一个实例
        // 都找不到（同一台类有两个 TypeInfo，对象挂在另一个上）；反过来，按名字/形状凑出来的
        // 「实例」全是元数据里成片的假阳性 —— 20:47 那次读数全是垃圾浮点就是这个原因。
        //
        // 真身只能靠**指针链**认：`AutoChessCameraPlugin@+0x18` → 相机本体，指纹是
        // `+0x18/+0x20/+0x28` 三个 `Camera`、`+0x30` 一个 `Transform`、`+0xC8` 回指插件。
        // 位姿偏移没变（`pos@0xD8` / `quat@0xE4` / `fov@0xF4`）：探针实测四元数平方和 = 1.000。
        let mut plug_cls = class_from_name_near(h, &all, "AutoChessCameraPlugin");
        if plug_cls.is_empty() {
            plug_cls = class_from_name(h, &all, "AutoChessCameraPlugin");
        }
        let mut best: Option<(usize, u64, usize)> = None; // (相机地址, 相机类, 插件地址)
        let mut first_ca: Option<usize> = None;
        let mut seen = 0usize;
        let mut passes = 0u32;
        let mut cls_total = plug_cls.len();
        loop {
        for (pl, _cls) in instances_of_any(h, &heap, &plug_cls, 4096) {
            seen += 1;
            let ca = w::rd_u64(h, pl + 0x18).unwrap_or(0) as usize;
            if ca == 0 {
                continue;
            }
            let ccls = w::rd_u64(h, ca).unwrap_or(0);
            if w::class_name(h, ccls).as_deref() != Some("CameraController") {
                continue;
            }
            if first_ca.is_none() {
                first_ca = Some(ca);
            }
            let cam_ok = [0x18usize, 0x20, 0x28].iter().all(|o| {
                let p = w::rd_u64(h, ca + o).unwrap_or(0);
                if p == 0 {
                    return false;
                }
                // 同反查那条：名字解析不出来不算反证（这一版客户端里类名串时有时无）
                match w::rd_u64(h, p as usize).and_then(|k| w::class_name(h, k)) {
                    Some(n) => n == "Camera",
                    None => true,
                }
            });
            let f = |o: usize| rd_f32(h, ca + o).unwrap_or(f32::NAN);
            let (px, py, pz) = (f(0xD8), f(0xDC), f(0xE0));
            let (qx, qy, qz, qw) = (f(0xE4), f(0xE8), f(0xEC), f(0xF0));
            let fov = f(0xF4);
            let qn = qx * qx + qy * qy + qz * qz + qw * qw;
            let backup = w::rd_u64(h, ca + 0xC8).unwrap_or(0) as usize;
            crate::log_line(
                app,
                &format!(
                    "[camera] 候选 插件=0x{pl:X} 相机=0x{ca:X} camRefs={cam_ok} quatNorm={qn:.3} fov={fov:.2} pos=({px:.2},{py:.2},{pz:.2}) 回指=0x{backup:X}"
                ),
            );
            // **回指也是硬判据**：`ca+0xC8` 必须指回这个插件实例（ADR-0085）
            if cam_ok
                && backup == pl
                && (1.0..=170.0).contains(&fov)
                && (0.5..=1.5).contains(&qn)
            {
                best = Some((ca, ccls, pl));
                break;
            }
            }
            passes += 1;
            if best.is_some() || passes >= 2 {
                break;
            }
            // **深查**（ADR-0084）：`class_from_name_near` 只扫名字串 ±64 MB，名字串与类结构离得远
            // 就会漏掉那个类 —— 表现是「类查得到几个、实例一个都没有」。全量找类约 5~10 s，
            // 所以 60 s 最多一次。
            let now_deep = now_ms();
            let last_deep = CAM_LAST_DEEP_MS.load(Ordering::SeqCst);
            if last_deep != 0 && now_deep.saturating_sub(last_deep) < 60_000 {
                break;
            }
            CAM_LAST_DEEP_MS.store(now_deep, Ordering::SeqCst);
            let full = class_from_name(h, &all, "AutoChessCameraPlugin");
            let extra: Vec<u64> = full.into_iter().filter(|c| !plug_cls.contains(c)).collect();
            crate::log_line(
                app,
                &format!(
                    "[camera] 深查：全量再补 {} 个类（上一轮 {}）",
                    extra.len(),
                    plug_cls.len()
                ),
            );
            if extra.is_empty() {
                break;
            }
            cls_total += extra.len();
            plug_cls = extra;
        }
        // **反查：从 `CameraController` 找插件**（ADR-0085）。
        //
        // 插件那条链依赖「按类名找得到 `AutoChessCameraPlugin` 的类指针」，实测同一个客户端
        // 换个进程就未必（2026-12-04 21:4x：类只有 2 个、扫出 64 个挂这个类指针的槽，
        // 但没有一个 `+0x18` 是 `CameraController`）。可是**控制器 `+0xC8` 回指插件** ——
        // 只要控制器在，插件地址就能拿到，完全不需要插件类名。
        let mut ctrl_seen = 0usize;
        if best.is_none() {
            // 窄窗找不到就全量找（和插件那条同样的兜底）：2026-12-04 21:48 的日志里
            // `反查：CameraController 类=0`，可插件类偏偏查得到 —— 差别就是窄窗的 ±64 MB。
            let mut ctrl_cls = class_from_name_near(h, &all, "CameraController");
            if ctrl_cls.is_empty() {
                ctrl_cls = class_from_name(h, &all, "CameraController");
            }
            for (ca, _c) in instances_of_any(h, &heap, &ctrl_cls, 4096) {
                if ca == 0 {
                    continue;
                }
                ctrl_seen += 1;
                let cam_ok = [0x18usize, 0x20, 0x28].iter().all(|o| {
                    let p = w::rd_u64(h, ca + o).unwrap_or(0);
                    if p == 0 {
                        return false;
                    }
                    // 名字**解析不出来时不当反证**：这一版客户端里类名串时有时无，
                    // `None` 就把一个真的相机否掉；真伪交给下面 `+0xC8` 回指 + 四元数 + fov。
                    match w::rd_u64(h, p as usize).and_then(|k| w::class_name(h, k)) {
                        Some(n) => n == "Camera",
                        None => true,
                    }
                });
                let f = |o: usize| rd_f32(h, ca + o).unwrap_or(f32::NAN);
                let (qx, qy, qz, qw) = (f(0xE4), f(0xE8), f(0xEC), f(0xF0));
                let fov = f(0xF4);
                let qn = qx * qx + qy * qy + qz * qz + qw * qw;
                let plug = w::rd_u64(h, ca + 0xC8).unwrap_or(0) as usize;
                let back = plug != 0 && w::rd_u64(h, plug + 0x18) == Some(ca as u64);
                if cam_ok && (1.0..=170.0).contains(&fov) && (0.5..=1.5).contains(&qn) && back {
                    let ccls = w::rd_u64(h, ca).unwrap_or(0);
                    crate::log_line(
                        app,
                        &format!(
                            "[camera] 反查命中 相机=0x{ca:X} 插件=0x{plug:X} pos=({:.2},{:.2},{:.2})",
                            f(0xD8),
                            f(0xDC),
                            f(0xE0)
                        ),
                    );
                    best = Some((ca, ccls, plug));
                    break;
                }
            }
            crate::log_line(
                app,
                &format!(
                    "[camera] 反查：CameraController 类={} 实例={} 命中={}",
                    ctrl_cls.len(),
                    ctrl_seen,
                    best.is_some()
                ),
            );
        }
        crate::log_line(
            app,
            &format!(
                "[camera] 类={} 实例={} 用时 {} ms",
                cls_total,
                seen,
                t0.elapsed().as_millis()
            ),
        );
        match best {
            Some((addr, cls, plug)) => {
                CAM_ADDR.store(addr, Ordering::SeqCst);
                CAM_CLASS.store(cls, Ordering::SeqCst);
                CAM_PLUGIN.store(plug, Ordering::SeqCst);
                CAM_MISSES.store(0, Ordering::SeqCst);
                // 认到了 → 退避回到最短，下次丢了地址能马上重试
                CAM_BACKOFF_MS.store(15_000, Ordering::SeqCst);
                crate::log_line(
                    app,
                    &format!("[camera] 采用 CameraController 0x{addr:X} plugin=0x{plug:X}"),
                );
            }
            None => {
                if let Some(ca) = first_ca {
                    crate::log_line(
                        app,
                        &format!(
                            "[camera] 没通过校验，布局 f32 @0x10..0x160（0x{ca:X}）：{}",
                            layout_line(h, ca, 0x10, 0x160)
                        ),
                    );
                }
                // 失败 → 退避翻倍（封顶 5 min）：不在对局里时不该一直扫堆
                let next = (wait * 2).min(300_000);
                CAM_BACKOFF_MS.store(next, Ordering::SeqCst);
                // 等待从「这一次扫完」起算。若从开始时算，72 s 的工期本身就把 30 s 等没了 ——
                // 退避等于没退（2026-12-08 04:55 实机就是这样：一轮接一轮）。
                CAM_LAST_TRY_MS.store(now_ms(), Ordering::SeqCst);
                crate::log_line(
                    app,
                    &format!(
                        "[camera] 没定位到相机（插件链没走通；不在对局里时正常）→ {} s 后再试",
                        next / 1000
                    ),
                );
                return;
            }
        }
    }

    // ② 地址还活着吗（换局会重建场景对象）
    //
    // 三层保护（ADR-0125）：
    //   ① **一次读失败不算死**：`rd_u64` 偶发瞬失败（这一版客户端换场景时进程会短暂停摆），
    //      旧代码一失败就把缓存地址清零 —— 清零就是全量重扫 16.5~90 s，期间位姿/档位全停。
    //   ② **先问插件**：`插件@+0x18` → 相机本体，0 ms 就能恢复；插件在换相机时不变
    //      （2026-12-08 04:04 / 04:12 两次重扫拿回的都是同一个 `plugin=0x3D43D4280`）。
    //      插件给回来的**还是同一个地址** → 就是这一拍没读出来，不算死，静默跳过。
    //   ③ **插件也不通**才丢缓存重扫，而且要连续 6 拍（≈1.5 s）都对不上才认它真死了。
    let mut addr = CAM_ADDR.load(Ordering::SeqCst);
    let cls = CAM_CLASS.load(Ordering::SeqCst);
    if w::rd_u64(h, addr) != Some(cls) {
        let plug_hint = CAM_PLUGIN.load(Ordering::SeqCst);
        let old = addr;
        match camera_from_plugin(h, plug_hint) {
            // 同一个对象：不是换了地址，而是这一拍读不出来
            Some((ca, _)) if ca == old => {
                CAM_MISSES.store(0, Ordering::SeqCst);
                return;
            }
            Some((ca, ccls)) => {
                CAM_ADDR.store(ca, Ordering::SeqCst);
                CAM_CLASS.store(ccls, Ordering::SeqCst);
                CAM_MISSES.store(0, Ordering::SeqCst);
                addr = ca;
                crate::log_line(
                    app,
                    &format!("[camera] 相机换了个地址，从插件恢复 0x{ca:X}（免重扫；旧 0x{old:X}）"),
                );
            }
            None => {
                if CAM_MISSES.fetch_add(1, Ordering::SeqCst) < 5 {
                    return;
                }
                // 插件那条也不成 → 才允许重新定位（不等冷却）
                CAM_ADDR.store(0, Ordering::SeqCst);
                CAM_LAST_TRY_MS.store(0, Ordering::SeqCst);
                CAM_MISSES.store(0, Ordering::SeqCst);
                crate::log_line(app, "[camera] 相机地址失效且插件链不通 → 重新定位（全量扫堆）");
                // **不清位姿**：清了前端只会看到 `null`，看不出「这个值是旧的」。旧值 + 年龄
                // （`camera_age_ms`）信息量更大，由前端决定要不要信。
                return;
            }
        }
    } else {
        CAM_MISSES.store(0, Ordering::SeqCst);
    }
    let plug = CAM_PLUGIN.load(Ordering::SeqCst);
    // **机位档位**（生产用，ADR-0081）：实机布局在插件 `+0x3C`。
    //
    // 锚点：`opt.txt`（2026-12-04 02:2x 实机）里 `m_option@0x30` 是 `Dictionary`2`、
    // `+0x38` 是 f32 `0.25`（`m_moveTime`），档位紧跟着在 `+0x3C`。
    // 旧探针读 dump 的 `+0x4C` 恒为 0 —— 那里实机是 `AutoChessObModelChecker` 指针的高 32 位
    // （指针 < 4 GB，高半恒 0），所以一直误以为「这一版没有这个字段」。
    if plug != 0 {
        if let Some(pt) = w::rd_i32(h, plug + 0x3C) {
            CAM_POS_TYPE.store(pt, Ordering::SeqCst);
        }
    }
    // 位姿：`m_cacheCameraPos@0xD8` / `m_cacheCameraRotation@0xE4` / `m_cacheFov@0xF4`
    // （2026-12-03 22:4x 探针实测：四元数平方和 = 1.000、fov = 40.0，偏移与 dump 一致。）
    //
    // **触发条件改成「位姿变了」**：以前看插件上的 `m_positionType`，但这一版插件布局跟 dump
    // 不一样（`+0x4C` 恒为 0），换档根本触发不到。位姿自己变了才是换机位的直接证据。
    // 换档有补间：变的那一拍先记 `change`，等 1.1 s 再记 `settled`；做投影用 `settled`。
    let read_pose = || -> [f32; 8] {
        let f = |o: usize| rd_f32(h, addr + o).unwrap_or(f32::NAN);
        [f(0xD8), f(0xDC), f(0xE0), f(0xE4), f(0xE8), f(0xEC), f(0xF0), f(0xF4)]
    };
    let cur = read_pose();
    // 读数新鲜度（ADR-0125）：只有「这一拍真的读到 8 个有限浮点」才算成功，否则年龄继续往上走。
    if cur.iter().all(|x| x.is_finite()) {
        CAM_SEEN_MS.store(now_ms(), Ordering::SeqCst);
    }
    set_camera_pose([cur[0], cur[1], cur[2]]);
    let changed = {
        let mut g = CAM_LAST_POSE.lock().unwrap_or_else(|e| e.into_inner());
        let ch = g.iter().zip(cur.iter()).any(|(a, b)| !(a == b) && (a - b).abs() > 1e-3);
        *g = cur;
        ch
    };
    let line = |tag: &str| {
        let [px, py, pz, qx, qy, qz, qw, fov] = cur;
        let cp = w::rd_i32(h, addr + 0xA4).unwrap_or(-1);
        let pt = w::rd_i32(h, plug + 0x3C).unwrap_or(-1);
        format!(
            "[camera] {tag} pos=({px:.3},{py:.3},{pz:.3}) rot=({qx:.4},{qy:.4},{qz:.4},{qw:.4}) fov={fov:.2} camPos={cp} posType={pt} plug=0x{plug:X}"
        )
    };
    if changed {
        crate::log_line(app, &line("change"));
        CAM_DUE_MS.store(now_ms() + 1_100, Ordering::SeqCst);
        CAM_PENDING.store(true, Ordering::SeqCst);
        return;
    }
    if CAM_PENDING.load(Ordering::SeqCst) && now_ms() >= CAM_DUE_MS.load(Ordering::SeqCst) {
        CAM_PENDING.store(false, Ordering::SeqCst);
        crate::log_line(app, &line("settled"));
        // **每档机位表**（ADR-0197 取证 → ADR-0199 解析投影的输入 → ADR-0194 起与构建无关）。
        //
        // 为什么读表这一步不再挂在 debug 上：ADR-0199 之后「解析投影」是覆盖层的**唯一**路径，
        // 它要 `m_option[posType]`；发行版里这张表一直是空的（`camera_projection_state().option`
        // 恒为 `None`），于是发行版覆盖层一行都画不出来。表本身只读 3 个槽 × 最多 36 条，
        // 一次 settle 一遍，可以忽略。
        let rows = camera_option_entries(h, plug);
        if !rows.is_empty() {
            *CAM_OPTIONS.lock().unwrap_or_else(|e| e.into_inner()) = rows.clone();
        }
        // 逐字段摊开的取证日志仍然只在 debug 构建写（每次换档十来行，发行版不刷日志）。
        #[cfg(debug_assertions)]
        dump_camera_frame(app, h, addr, plug, &cur, &rows);
    }
}

/// **相机取证**（ADR-0197 / ADR-0194）：换档 settle 那一拍，把「每档机位表」与地图原点 / 缩放摊一行。
///
/// 为什么需要它：离线验证（`.dev/_cam_fit.py` / `_affine_check.py`）已经确认「格 → 屏幕」是
/// 透视，且三档的 `m_cacheCameraRotation` / `m_cacheFov` 一字不差却解释不了三档投影差
/// （RMS 40~70 px）—— 真正决定投影的字段还没读到。`.dev/memprobe/opt.txt` 显示插件
/// `+0x30` 的 `Dictionary<PositionType, Param>` 就是每档机位表（`pos.y − 表.x`、`pos.z − 表.y`
/// 同局恒定）。
///
/// `rows` 由调用方读好传进来（ADR-0194 起读表本身每次 settle 都做、与构建无关，见上面那段）；
/// **这个函数只负责把表摊成日志**，所以仍然只在 debug 构建调用：发行版连它都不编译。
#[cfg(all(target_os = "windows", debug_assertions))]
fn dump_camera_frame(
    app: &tauri::AppHandle,
    h: w::Handle,
    cam: usize,
    plug: usize,
    pose: &[f32; 8],
    rows: &[(i32, [f32; 4])],
) {
    let f = |o: usize| rd_f32(h, cam + o).unwrap_or(f32::NAN);
    // `m_overrideScale@0x9C` 是 `bool hasValue`（int），值在 `+0xA0`；`m_cameraPosition@0xA4` 是枚举；
    // `m_isPerspectiveCameraOn@0xBC` 直接回答「透视还是正交」（`.dev/memprobe/src/main.rs` 的口径）。
    let i = |o: usize| w::rd_i32(h, cam + o).unwrap_or(-1);
    let [px, py, pz, qx, qy, qz, qw, fov] = *pose;
    let pt = w::rd_i32(h, plug + 0x3C).unwrap_or(-1);
    crate::log_line(
        app,
        &format!(
            "[camera-opt] posType={pt} pos=({px:.3},{py:.3},{pz:.3}) \
             rot=({qx:.4},{qy:.4},{qz:.4},{qw:.4}) fov={fov:.2} \
             origin=({:.3},{:.3},{:.3}) scaleHas={} scale={:.3} camPosEnum={} perspective={}",
            f(0x90),
            f(0x94),
            f(0x98),
            i(0x9C),
            f(0xA0),
            i(0xA4),
            i(0xBC)
        ),
    );
    if rows.is_empty() {
        crate::log_line(
            app,
            &format!("[camera-opt] table 没读到 {}", camera_option_raw(h, plug)),
        );
    } else {
        let body = rows
            .iter()
            .map(|(k, v)| {
                format!(
                    "{k}=({:.3},{:.3},{:.3},size={:.3})",
                    v[0], v[1], v[2], v[3]
                )
            })
            .collect::<Vec<_>>()
            .join(" ");
        crate::log_line(app, &format!("[camera-opt] table {} 条: {body}", rows.len()));
    }
    crate::log_line(app, &format!("[camera-opt] ctrl{}", camera_ctrl_raw(h, cam)));
    // `CameraSettings`（插件 `+0x28`）只读条目数：判断它是不是第二张表，不猜它的布局。
    let cs = w::rd_u64(h, plug + 0x28).unwrap_or(0) as usize;
    if cs >= 0x1_0000 {
        let cnt = [0x18usize, 0x20]
            .iter()
            .find_map(|o| w::rd_i32(h, cs + o).filter(|c| (0..=256).contains(c)))
            .unwrap_or(-1);
        crate::log_line(app, &format!("[camera-opt] CameraSettings=0x{cs:X} count≈{cnt}"));
    }
}

/// `m_option`（插件 `+0x30`）的读法：**这一版是 `Dictionary<PositionType, Param{Vector3;float}>`，
/// Entry 步长 0x1C、`value` 从 `entry+0x0C` 开始内联**（`.dev/memprobe/src/main.rs` 的实测口径：
/// `_entries@0x18` 是数组、`_count@0x20` 是 u64，数组数据从 `+0x20` 起）。
/// 2026-12-11 实机按这个读法仍然取不出条目，所以这里改成**探测式**：`+0x30/+0x40/+0x50` 三个槽
/// 都试、`count` 试 `+0x18/+0x20`、entries 在 `+0x18..=+0x50` 里逐指针验。
///
/// 不挂 `debug_assertions`（ADR-0194）：这张表是解析投影的输入，release 也要读；
/// 只有把它写进日志的那部分留在 `dump_camera_frame` 里。
#[cfg(target_os = "windows")]
fn camera_option_entries(h: w::Handle, plug: usize) -> Vec<(i32, [f32; 4])> {
    for off in [0x30usize, 0x40, 0x50] {
        let Some(dict) = w::rd_u64(h, plug + off) else { continue };
        let dict = dict as usize;
        if dict < 0x1_0000 {
            continue;
        }
        if let Some(v) = try_option_entries(h, dict) {
            if !v.is_empty() {
                return v;
            }
        }
    }
    Vec::new()
}

/// 对一个 `Dictionary` 对象试各种「count / entries」组合，验到能读出合理条目为止。
#[cfg(target_os = "windows")]
fn try_option_entries(h: w::Handle, dict: usize) -> Option<Vec<(i32, [f32; 4])>> {
    for cnt_off in [0x20usize, 0x18] {
        let Some(count) = w::rd_i32(h, dict + cnt_off) else { continue };
        if !(1..=64).contains(&count) {
            continue;
        }
        for ent_off in (0x18..=0x50usize).step_by(8) {
            if ent_off == cnt_off || ent_off == cnt_off + 4 {
                continue;
            }
            let Some(entries) = w::rd_u64(h, dict + ent_off) else { continue };
            let entries = entries as usize;
            if entries < 0x1_0000 {
                continue;
            }
            let mut rows = Vec::new();
            let mut ok = true;
            for k in 0..count as usize {
                let e = entries + 0x20 + k * 0x1C;
                let Some(key) = w::rd_i32(h, e + 8) else { ok = false; break };
                if !(0..=64).contains(&key) {
                    ok = false;
                    break;
                }
                let f = |o: usize| rd_f32(h, e + o).unwrap_or(f32::NAN);
                if !f(0x0C).is_finite() || !f(0x18).is_finite() {
                    ok = false;
                    break;
                }
                rows.push((key, [f(0x0C), f(0x10), f(0x14), f(0x18)]));
            }
            if ok && !rows.is_empty() {
                return Some(rows);
            }
        }
    }
    None
}

/// 原始布局摊开（ADR-0197）：条目取不出来时，把 `dict+0x10..+0x60` 每 8 字节打出来，
/// 哪一格像 `entries` / `count` 一眼能看出来，不用再猜。
#[cfg(all(target_os = "windows", debug_assertions))]
fn camera_option_raw(h: w::Handle, plug: usize) -> String {
    let dict = w::rd_u64(h, plug + 0x30).unwrap_or(0) as usize;
    if dict < 0x1_0000 {
        return format!("dict=0x{dict:X}（无效）");
    }
    let cls = w::rd_u64(h, dict).unwrap_or(0);
    let name = w::class_name(h, cls).unwrap_or_else(|| "?".into());
    let mut out = format!("dict=0x{dict:X} cls={name}");
    for off in (0x10..=0x60).step_by(8) {
        let v = w::rd_u64(h, dict + off).unwrap_or(0);
        out.push_str(&format!(" +{off:#x}=0x{v:X}"));
    }
    out
}

/// `CameraController` 的位置字段区原始值（`+0x80..+0xC0`）：`m_originPos` / `overrideScale` /
/// `cameraPosition` / `isPerspectiveCameraOn` 全都读到 0，所以把这一段按 f32 两两摊开对偏移。
#[cfg(all(target_os = "windows", debug_assertions))]
fn camera_ctrl_raw(h: w::Handle, cam: usize) -> String {
    let mut out = String::new();
    for off in (0x80..=0xC0).step_by(8) {
        let f0 = rd_f32(h, cam + off).unwrap_or(f32::NAN);
        let f1 = rd_f32(h, cam + off + 4).unwrap_or(f32::NAN);
        let i0 = w::rd_i32(h, cam + off).unwrap_or(-1);
        out.push_str(&format!(" +{off:#x}=({f0:.3},{f1:.3}|i{i0})"));
    }
    out
}

/// **只找服务端状态对象**（ADR-0137）：`status_addr` 掉了不必重找整张出怪表。
///
/// 服务端那份 `AutoChessBattleSceneStatus` 是**形状可搜的单对象**，而「重扫」会连带把 15 回合的
/// 出怪表重找一遍（那是贵的那部分）。所以 `poll` 报「没扫到服务端状态」时先用这个：
/// 只扫「提示区段 → 放宽 24 MB」，命中就把它接回缓存，一步全量扫都不做。
///
/// 选型沿用 `scan_scope` ⑤ 那套判据：类名必须对得上、两个 List 得真的存在、**没过期**的优先。
#[cfg(target_os = "windows")]
fn find_status_only(
    h: w::Handle,
    hint: &[(usize, usize)],
    all: &[(usize, usize)],
    // 元数据锚点这里用不上了（状态判据不依赖它，ADR-0137 §6.4），留着是为了调用方签名一致
    _anchor: u64,
    // 本局阶段头（`state / round / forceEndTs`）：能和它对上的那份优先
    chain_head: Option<(i32, i32, i64)>,
    // 缓存的 302 协议对象（地址 + 类指针 + 是不是 300 的）：O(1) 直接读 `+0x18`，不用扫提示窗口（ADR-0152）
    proto: Option<(usize, u64, bool)>,
) -> Option<(usize, u64)> {
    use std::collections::{HashMap, HashSet};
    // ---- 快路：协议对象还在 → status = `[proto+off]` ----
    if let Some((pva, pcls, is_all)) = proto {
        if let Some((sva, cls)) = status_from_proto(h, pva, pcls, is_all) {
            if let Some(st) = read_status(h, sva) {
                let now = now_secs();
                if !stale_status_at(st.state, st.force_end, now)
                    && !status_before_match(
                        st.state,
                        st.force_end,
                        now,
                        MATCH_START_AT.load(Ordering::SeqCst),
                    )
                {
                    return Some((sva, cls));
                }
            }
        }
    }
    // ---- 静态链（ADR-0247）：服务静态单例 → 协议列表 → 当前 ChangeStatusDn ----
    // 比提示窗口扫描便宜得多（几十次点读）；链断了再走下面的提示 / 放宽扫描。
    if let Some((sva, cls)) = status_from_service_chain(h) {
        return Some((sva, cls));
    }
    if hint.is_empty() {
        return None;
    }

    let empty = HashSet::new();
    let mut cands: Vec<(usize, u64)> = Vec::new();
    // 只为找状态对象：元数据区间传一个不可能命中的值，把「玩家运行时 / 自战」那两条判据关掉
    // （状态判据现在不依赖它，见 `probes_in` ②-1）
    let (meta_lo, meta_hi) = (1u64, 0u64);
    let status_class = STATUS_CLASS.load(Ordering::SeqCst);
    let wide = widen_regions(hint, 24 * 1024 * 1024, all);
    for scope in [hint.to_vec(), wide] {
        if scope.is_empty() {
            continue;
        }
        for p in for_each_chunk(h, &scope, |hh, part| {
            vec![probes_in(
                hh,
                part,
                &empty,
                1,
                0,
                meta_lo,
                meta_hi,
                chain_head,
                status_class,
                PROTO_CLASS.load(Ordering::SeqCst),
                ALLSTATE_CLASS.load(Ordering::SeqCst),
            )]
        }) {
            // 协议对象 → status（ADR-0152）：`+0x18` / `+0x18+0x48`
            for (pva, _) in &p.proto {
                if let Some(sv) = w::rd_u64(h, pva + PROTO_STATUS_OFF) {
                    if sv != 0 {
                        cands.push((sv as usize, w::rd_u64(h, sv as usize).unwrap_or(0)));
                    }
                }
            }
            for (ava, _) in &p.allstate {
                if let Some(sv) = w::rd_u64(h, ava + ALLSTATE_STATUS_OFF) {
                    if sv != 0 {
                        cands.push((sv as usize, w::rd_u64(h, sv as usize).unwrap_or(0)));
                    }
                }
            }
            // 和链上阶段头对得上的那批单独收着（ADR-0148）；类指针命中的那批（ADR-0149）
            // 不依赖阶段头，两份合起来当候选。
            cands.extend(p.status_exact);
            cands.extend(p.status_chain);
            cands.extend(p.status);
        }
        if !cands.is_empty() {
            break;
        }
    }
    let now = now_secs();
    let mut names: HashMap<u64, bool> = HashMap::new();
    let mut best: Option<(usize, u64, bool, i64, i32)> = None; // (地址, 类, 未过期, force_end, round)
    for (va, cls) in cands {
        let ok = *names.entry(cls).or_insert_with(|| {
            w::class_name(h, cls)
                .map(|n| n.contains("AutoChessBattleSceneStatus"))
                .unwrap_or(false)
        });
        if !ok {
            continue;
        }
        let Some(st) = read_status(h, va) else { continue };
        // 两个 List 必须真的在（`+0x28` 玩家们 / `+0x30` 敌人）：只看形状会挑到别的对象上
        let players_lp = w::rd_u64(h, va + 0x28).unwrap_or(0);
        let enemies_lp = w::rd_u64(h, va + 0x30).unwrap_or(0);
        if list_size(h, players_lp).is_none() || list_size(h, enemies_lp).is_none() {
            continue;
        }
        let live = !stale_status_at(st.state, st.force_end, now);
        // **只要没过期的**：把上一局那份接回缓存只会让 `cache_invalid` 每拍都拒，
        // 变成「接回 → 失效 → 再接回」。过期的那份交给完整重扫去处理（它有自己的那套判定）。
        if !live {
            continue;
        }
        // **还得是「本局的」**：`stale_status_at` 只看「放太久」，上一局的结算对象（state 7/8）
        // 被它豁免 —— 可 `cache_invalid` 用的是另一条闸（`force_end` 早于本局开赛）。
        // 两条闸不一致的后果已经实测过：2026-12-09 02:40 那局接回上一局那份 75 次、75 次被拒。
        if status_before_match(
            st.state,
            st.force_end,
            now,
            MATCH_START_AT.load(Ordering::SeqCst),
        ) {
            continue;
        }
        // 有阶段头时**优先**选对得上的那份（`state` + `round`，`forceEndTs` 允许 0 或 ±2 s）；
        // 但对不上不等于不能用 —— 客户端的状态对象本来就会滞后一个阶段（服务端推下来才更新），
        // 接一份「本局的、上一阶段的」进去，比让 `status_addr` 一直空着（每 20 s 白扫一趟）强。
        let chain_ok = chain_head
            .map(|(hs, hr, hf)| {
                st.state == hs
                    && st.round == hr
                    && (st.force_end == 0 || (st.force_end - hf).abs() <= 2)
            })
            .unwrap_or(false);
        let better = match best {
            None => true,
            Some((_, _, b_chain, b_fe, b_round)) => {
                if chain_ok != b_chain {
                    chain_ok
                } else {
                    st.force_end > b_fe || (st.force_end == b_fe && st.round > b_round)
                }
            }
        };
        if better {
            best = Some((va, cls, chain_ok, st.force_end, st.round));
        }
    }
    best.map(|(va, cls, _, _, _)| (va, cls))
}

/// 一批地址各自落在哪些区段（给下一次「区域提示」用）。
#[cfg(target_os = "windows")]
fn regions_of(addrs: &[usize], all: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    for &a in addrs {
        if let Some(&r) = all.iter().find(|&&(b, s)| a >= b && a < b + s) {
            if !out.contains(&r) {
                out.push(r);
            }
        }
    }
    out
}

/// 一趟扫的成本（`[scan]` 行用；ADR-0137：扫描的成本必须能在日志里看见）。
#[cfg(target_os = "windows")]
#[derive(Clone, Copy, Debug, Default)]
struct ScanStat {
    /// 读了几遍堆（合并后正常是 1；字符串集合要重收时是 2）
    pass: u32,
    /// 扫了多少个区段、读了多少 MB
    segs: usize,
    mb: f64,
    /// 三类候选各多少条（`命中` / `状态` / `记录板`）
    hits: usize,
    status: usize,
    /// **和链上阶段头对得上**的状态候选数（`[scan]` 的 `链=`）：这一批不设上限（ADR-0148），
    /// 有几个就说明「真正那一份在不在候选里」。
    status_chain: usize,
    /// **类指针命中**的状态候选数（`[scan]` 的 `类=`）：这一批不设上限（ADR-0149），
    /// 不依赖链上阶段头；≥1 就说明真身已经进了候选。
    status_exact: usize,
    /// **协议对象**候选数（`[scan]` 的 `协议=`）：302/300 的实例，正常 1~2 个（ADR-0152）。
    proto: usize,
    /// 这一趟是否包含「全量」那一档
    full: bool,
    /// 这一趟用的元数据锚点（0 = 还没认出来）：worker 拿它留给下一趟，省掉一次反推
    anchor: u64,
    /// 状态候选里**类名对得上**的个数（`[scan]` 的 `状态名=`）
    status_named: u32,
    /// 这一趟有没有选出「本拍的状态对象」（`[scan]` 的 `状态选=`）
    status_pick: bool,
    /// 选中的那个状态对象地址（0 = 没选出来）。跨回合对比这个地址，就能看出
    /// 「是不是一直捡回同一份不带载荷的副本」（ADR-0138）
    status_pick_addr: usize,
}

/// 在一个**区段集合**里扫一遍。`cached_strings` 有值就跳过第一遍（字符串跨局不变）。
#[cfg(target_os = "windows")]
type ScanOk = (
    Found,
    Vec<(usize, usize)>,
    std::sync::Arc<std::collections::HashSet<u64>>,
    ScanStat,
);

#[cfg(target_os = "windows")]
fn scan_scope(
    handle: w::Handle,
    scope: &[(usize, usize)],
    all: &[(usize, usize)],
    cached_strings: Option<std::sync::Arc<std::collections::HashSet<u64>>>,
    // 上一轮认到的 `AutoChessDataCenter`（地址 + 类指针）：增量扫时 `mode_` 字符串对象不在
    // 这一轮的区段里 → 锚点扫不到它，但对象还在，类名还对就沿用它
    prev_center: Option<(usize, u64)>,
    // 上一轮认到的「元数据锚点」（任意一个本局对象的类指针）：状态 / 记录板两组形状判据
    // 先用它圈出类指针所在的那片元数据。0 = 还不知道 → 让 `probes_in` 从第一条命中反推
    anchor: u64,
    // 上一轮认到的对局根对象（地址 + 类指针）：还在就直接用，**不要再全堆找它**
    prev_sd: Option<(usize, u64)>,
    // 上一轮认到的协议对象（地址 + 类指针 + 是不是 300）：status 直接 `[proto+off]`（ADR-0152）；
    // 提示档没扫到协议对象时也靠它把 status 接回来，不必等下一次全量。
    prev_proto: Option<(usize, u64, bool)>,
    // 这一档是不是「全量」（整个私有堆）：`find_battle_scene` / `find_center_by_class`
    // 两个都是**全堆搜索**（前者找两遍，约 7 s），只有全量那一档才值得做
    full_scope: bool,
) -> Option<ScanOk> {
    use std::collections::HashSet;
    use std::sync::Arc;

    // ---- ① 字符串 ----
    //
    // **必须收全堆**（ADR-0137）：字符串对象是全局资源（跨局不变），但它们散落在整个私有堆里。
    // 以前在一段「提示区段」上收，收完就把这份**不完整**的集合塞进缓存，接着的每一趟扫都拿它
    // 去配对 —— 少一个锚点就少一整张表，表现是「全量扫过了却还是 `扫描：none`」。
    // 现在只要集合是空的就对着 `all` 收一遍；收全了就一直用到进程换掉为止。
    let mut pass = 0u32;
    let strings: Arc<HashSet<u64>> = match cached_strings {
        Some(s) if !s.is_empty() => s,
        _ => {
            pass += 1;
            let v = for_each_chunk(handle, all, strings_in);
            Arc::new(v.into_iter().collect())
        }
    };
    if strings.is_empty() {
        return None;
    }
    let lo = *strings.iter().min()?;
    let hi = *strings.iter().max()?;

    // ---- ② 元数据邻域：状态 / 记录板两组形状判据都靠它先粗筛 ----
    //
    // 这一段原来拿「字符串对象的类指针」当锚点，2026-12-09 01:10 那局实测**整局一个状态对象
    // 都没扫到**（`[poll] status_addr=false` 156/156 拍）：那批字符串里有已经回收的地址，
    // 拿它的首字当真，锚点就落在别的元数据片里，±512 MB 把真要找的类全排除在外了。
    // 现在只信**本局对象**的类指针（表 / 场景 / 状态 / 根对象，任一）；还不知道就传 0，
    // 由 `probes_in` 从扫到的第一条命中反推（同样只信本局对象的类指针）。
    let meta = if anchor != 0 {
        (
            anchor.saturating_sub(0x2000_0000),
            anchor.saturating_add(0x2000_0000),
        )
    } else {
        (0u64, 0u64) // 「还不知道」：`probes_in` 会自己补
    };

    // ---- ② 候选对象：**一遍**读堆，同时收命中 / 状态 / 记录板三类（ADR-0137）----
    //
    // 「链上阶段头」用**上一拍**那份对局根对象读（这一拍的还不知道，得等扫完）：
    // 和它对得上的状态候选单独收、不设上限（ADR-0148）。根对象换过了 / 读不出来就传 `None`，
    // 退回老口径 —— 那只是少了条捷径，不影响判定。
    let chain_hint = prev_sd
        .filter(|(va, cls)| w::rd_u64(handle, *va) == Some(*cls))
        .and_then(|(va, _)| read_chain_head(handle, va));

    // ---- ②a 类指针（ADR-0149 / ADR-0152）：全量档按名字认一次，之后整个进程一直用 ----
    //
    // 一次认四个类：状态类（候选桶用）＋ 302 / 300 协议类（协议锚点用）＋
    // `AutoChessService`（服务静态单例链入口，ADR-0247）。名字串在映射区、
    // 类结构在私有堆，相距约 1 GB，所以必须拆开扫；四个名字共用一遍扫描。
    // 认出来之后还会写进 `classes.txt`（ADR-0152），HUD 重启不用再认。
    let mut status_class = STATUS_CLASS.load(Ordering::SeqCst);
    let mut proto_class = PROTO_CLASS.load(Ordering::SeqCst);
    let mut allstate_class = ALLSTATE_CLASS.load(Ordering::SeqCst);
    let mut service_class = SERVICE_CLASS.load(Ordering::SeqCst);
    let mut status_is_srv = false;
    if (status_class == 0 || proto_class == 0 || service_class == 0) && full_scope {
        let now = now_ms();
        if now.saturating_sub(LAST_STATUS_CLASS_TRY_MS.load(Ordering::SeqCst)) > 60_000 {
            LAST_STATUS_CLASS_TRY_MS.store(now, Ordering::SeqCst);
            const NAMES: [&str; 4] = [
                "AutoChessBattleSceneStatus",
                "AutoChessBattleSceneChangeStatusDn",
                "AutoChessBattleSceneAllStateSyncDn",
                "AutoChessService",
            ];
            let module = w::regions_module(handle);
            let mut classes = class_from_names_split(handle, &module, all, &NAMES);
            if classes.is_empty() {
                // 有的构建会把 metadata 读进私有堆：退回全堆再试一次
                classes = class_from_names_split(handle, all, all, &NAMES);
            }
            for (cls, idx) in classes {
                match idx {
                    0 => {
                        let ns = w::rd_u64(handle, cls as usize + 0x18)
                            .and_then(|p| read_cstr(handle, p, 96))
                            .unwrap_or_default();
                        let is_srv = ns.contains("AutoChess.Server");
                        // 同名类不止一个：优先 `Torappu.UI.AutoChess.Server` 那个
                        if status_class == 0 || (is_srv && !status_is_srv) {
                            status_class = cls;
                            status_is_srv = is_srv;
                        }
                    }
                    1 if proto_class == 0 => proto_class = cls,
                    2 if allstate_class == 0 => allstate_class = cls,
                    3 if service_class == 0 => {
                        // 同名候选不止一个：要命名空间是 `AutoChess.Server` 那个真类
                        let ns = w::rd_u64(handle, cls as usize + 0x18)
                            .and_then(|p| read_cstr(handle, p, 96))
                            .unwrap_or_default();
                        if ns.contains("AutoChess.Server") {
                            service_class = cls;
                        }
                    }
                    _ => {}
                }
            }
            if status_class != 0 {
                STATUS_CLASS.store(status_class, Ordering::SeqCst);
            }
            if proto_class != 0 {
                PROTO_CLASS.store(proto_class, Ordering::SeqCst);
            }
            if allstate_class != 0 {
                ALLSTATE_CLASS.store(allstate_class, Ordering::SeqCst);
            }
            if service_class != 0 {
                SERVICE_CLASS.store(service_class, Ordering::SeqCst);
            }
            if status_class != 0 || proto_class != 0 || service_class != 0 {
                save_classes(handle);
            }
            #[cfg(debug_assertions)]
            eprintln!(
                "[scan] 类指针 = status 0x{status_class:X} / proto 0x{proto_class:X} / allstate 0x{allstate_class:X} / service 0x{service_class:X}（按名字认出）"
            );
        }
    }

    pass += 1;
    let mut probes = Probes::default();
    for p in for_each_chunk(handle, scope, |h, part| {
        vec![probes_in(
            h,
            part,
            &strings,
            lo,
            hi,
            meta.0,
            meta.1,
            chain_hint,
            status_class,
            proto_class,
            allstate_class,
        )]
    }) {
        probes.merge(p);
    }
    let mut stat = ScanStat {
        pass,
        segs: scope.len(),
        mb: probes.bytes as f64 / 1e6,
        hits: probes.hits.len(),
        status: probes.status.len(),
        status_chain: probes.status_chain.len(),
        status_exact: probes.status_exact.len(),
        proto: probes.proto.len() + probes.allstate.len(),
        full: false,
        // 本趟用的锚点：调用方传了就用它，没传就用这一遍从命中反推出来的那个
        anchor: if anchor != 0 { anchor } else { probes.anchor },
        status_named: 0,
        status_pick: false,
        status_pick_addr: 0,
    };
    let hits = probes.hits;
    if hits.is_empty() {
        return None;
    }

    // ---- ②b 本局场景数据（`SceneGameData`）：**不等出怪表**，准备阶段就可能有 ----
    // （ADR-0045：`mode_` 前缀的槽 = `modeId` 字段；对象 = 槽 − 0x10）
    let scene = find_scene(handle, &hits);

    // ---- ②b' 本局信息（`AutoChessDataCenter`，ADR-0055）：**确认本局信息 / 选策略阶段就有** ----
    // 那一屏已经把首领 / 隐藏首领 / 禁用盟约显示在屏幕上了 —— 数据就在这个单例里。
    // 同一套锚点（指向 `mode_*` 的槽），只是对象偏移是 +0x50（`modeId`）而不是 +0x10。
    // `find_data_center` 内部已经只认 fresh 的候选（见该函数里的注释）
    let center = find_data_center(handle, &hits, false)
        .or_else(|| {
            // 兜底：上一轮那份还在（类名对得上）就直接用 —— 增量扫漏掉锚点不该让本局信息消失，
            // 否则「战场 / 自战」这些挂在 DataCenter 上的读数会随着扫描方式时有时无。
            let (va, cls) = prev_center?;
            if w::rd_u64(handle, va) != Some(cls) {
                return None;
            }
            read_center_scene(handle, va).map(|sc| (va, cls, sc))
        })
        .or_else(|| {
            // 最后兜底：按**类名**找（不依赖 `mode_*` 锚点）。见 `find_center_by_class` 的注释。
            // 这是又一次全堆实例搜索（约 2 s），同样只留给全量档。
            if !full_scope {
                return None;
            }
            let anchor = scene.as_ref().map(|(_, cls, _)| *cls).unwrap_or(0);
            find_center_by_class(handle, all, anchor)
        });

    // ---- ②c 记录板的玩家对象（ADR-0047）：策略锚在 `band_*` 槽上，布阵靠形状扫 ----
    let static_players = find_static_players(handle, &hits);
    // ---- ②d 布阵字典：`SceneGameData` 往上爬两级 → `playerRunTimeData`（实机确认的唯一路）----
    // 本局的根对象（`AutoChessBattleSceneData`）：状态 / 场景 / 排期 / 玩家都挂在它下面（ADR-0054）
    // **根对象优先沿用上一轮那个**：`find_battle_scene` 要在**整个堆**里找两遍
    // 「谁指着 scene / 谁指着 scene 的 module」，3.7 GB × 2 ≈ 7 s —— 这是 2026-12-09 那局
    // 每趟扫 10~15 s 的主因（`[scan] 提示/放宽 段=4 2.0 MB … 10620 ms`：只读了 2 MB，时间全在这儿）。
    // 根对象地址是稳定的（换阶段时 `relocate_root` 会就地重定位它），所以只要对象头还对，
    // 就不该为它再扫一遍堆；对不上才回到老的找法。
    let sd = prev_sd
        .filter(|(va, cls)| *cls != 0 && w::rd_u64(handle, *va) == Some(*cls))
        .map(|(va, _)| va)
        .or_else(|| {
            // 只在全量档找：`find_battle_scene` 要在整个堆里找两遍（约 7 s），
            // 而「提示 / 放宽」那两档只扫几十 MB —— 花 7 s 去找一个不在窗口里的父对象不值
            // （2026-12-09 02:40 那局：`提示 段=4 22.8 MB … 10355 ms`）。
            if full_scope {
                scene
                    .as_ref()
                    .and_then(|(va, _, _)| find_battle_scene(handle, *va, all))
            } else {
                None
            }
        });
    // **本局阶段头**（客户端链上根对象）：`state / round / forceEndTs`。
    // 堆里可能还留着上一局的 `AutoChessBattleSceneStatus`，它的 forceEndTs 是上一局的；
    // 下面 ⑤ 选服务端状态对象时先对这三个数，对不上的一律不选（2026-12-02 反复踩）。
    let chain_head = sd.and_then(|sd| read_chain_head(handle, sd));
    let runtime_dict = sd.and_then(|sd| runtime_dict_of(handle, sd));

    // ---- ④ 战场状态对象（判据见 `status_shape_at`；候选已在 `probes_in` 收好）----
    //
    // **先用「和链上阶段头对得上」的那一批**：它们才是这一拍真的状态对象，通常个位数。
    // 对不上的一批（客户端滞后一个阶段的旧对象、形状撞上的垃圾）只在链上那批一个都没有时才用。
    //
    // 为什么要分两批（2026-12-09 06:00 那局）：候选有 62,664 个、散在几千个「类指针」上，
    // 而类名每个类只能解一次（系统调用），于是有一道上限；真正那份排在后面就被挤掉了 ——
    // 表现是 `状态=62664 状态名=0 状态选=false`，整局读不到层数。链上对得上的那批天然很小，
    // 上限就再也挤不掉它。
    let status_now = now_secs();
    let status_live = |st: &LiveStatus| st.force_end == 0 || st.force_end >= status_now - 5;
    // **对本局阶段头**：state / round / forceEndTs 全对上（forceEnd 允许 ±2 s）。
    let matches_chain = |st: &LiveStatus| {
        chain_head.is_some_and(|(hs, hr, hf)| {
            st.state == hs && st.round == hr && (st.force_end - hf).abs() <= 2
        })
    };
    // **0 时间戳的宽版**：R1 开打时状态对象的 `forceEndTs` 还是 0（服务端没写），这时只要
    // `state` / `round` 与链上阶段头一致就认（ADR-0076）。
    let matches_chain_loose = |st: &LiveStatus| {
        chain_head.is_some_and(|(hs, hr, hf)| {
            st.state == hs && st.round == hr && (st.force_end == 0 || (st.force_end - hf).abs() <= 2)
        })
    };

    // 在一批候选里选一份：类名收口 → 排除上一局那份 → 两个 List 得在 → 链 / stale / tie-break
    //
    // `require_name`：链上那一批（ADR-0148）传 `false` —— **类名读不出也放过**，只靠
    // 「形状 + 链上阶段头 + 两个 List + 不是上一局」这几道闸。类名读得出但不是这个类的，
    // 仍然要跳过（那确实是别的对象）；只有「读不出」才享受这条宽免。
    let pick_status = |cands: &[(usize, u64)], require_name: bool| -> (Option<(usize, LiveStatus)>, u32) {
        use std::collections::HashMap as Map;
        // 「被否掉的那份」按本拍阶段头的回合判（没有阶段头时按 0，等于不挡）
        let pick_round = chain_head.map(|(_, r, _)| r).unwrap_or(0);
        let mut by_cls: Map<u64, Vec<usize>> = Map::new();
        for &(va, cls) in cands {
            let slot = by_cls.entry(cls).or_default();
            // 每类留 64 个：客户端会留多份克隆，几个可能全是旧的
            if slot.len() < 64 {
                slot.push(va);
            }
        }
        let mut best: Option<(usize, LiveStatus)> = None;
        let mut named: u32 = 0;
        for (cls, vas) in &by_cls {
            let name = w::class_name(handle, *cls);
            let matched = name
                .as_deref()
                .map(|n| n.contains("AutoChessBattleSceneStatus"))
                .unwrap_or(false);
            if matched {
                named = named.saturating_add(vas.len() as u32);
            } else if require_name || name.is_some() {
                // 要类名，或类名分明读出来了却对不上（那真是别的对象）→ 跳过
                continue;
            }
            for &va in vas {
                // 刚被「层数整张全 0」否掉的那份：这一趟先跳过（6 s 后自动放行）
                if status_rejected(va, pick_round) {
                    continue;
                }
                let Some(st) = read_status(handle, va) else { continue };
                // **上一局那份绝不能被选成「本局这一拍的状态」**（ADR-0072）：它的 `forceEndTs`
                // 早于本局开赛。这道闸以前只在 worker 采用时做，于是选型会先挑中上一局那份、
                // 再被剥掉 —— 每个回合 `status_addr` 掉一次、每 20 s 白扫一趟
                // （2026-12-09 02:40 那局：接回同一个旧地址 75 次、75 次被拒）。
                if status_before_match(
                    st.state,
                    st.force_end,
                    status_now,
                    MATCH_START_AT.load(Ordering::SeqCst),
                ) {
                    continue;
                }
                let players_lp = w::rd_u64(handle, va + 0x28).unwrap_or(0);
                let enemies_lp = w::rd_u64(handle, va + 0x30).unwrap_or(0);
                if list_size(handle, players_lp).is_none() || list_size(handle, enemies_lp).is_none()
                {
                    continue;
                }
                let hit = matches_chain(&st);
                // `forceEndTs` 还没写的那份：必须和阶段头对得上（state + round），否则 0 时间戳
                // 会把上一局 / 别的房间的残骸放进来
                if st.force_end == 0 && !matches_chain_loose(&st) {
                    continue;
                }
                let better = match &best {
                    None => true,
                    Some((bva, b)) => {
                        let b_hit = matches_chain(b);
                        if hit != b_hit {
                            hit // 阶段头对上的优先
                        } else {
                            let live = status_live(&st);
                            let b_live = status_live(b);
                            if live != b_live {
                                live // 当前的在 stale 前面
                            } else if st.force_end != b.force_end || st.round != b.round {
                                st.force_end > b.force_end
                                    || (st.force_end == b.force_end && st.round > b.round)
                            } else {
                                // 全部打平 = 同一个状态的几份副本：挑带盟约层数的那份
                                status_bond_richness(handle, va) > status_bond_richness(handle, *bva)
                            }
                        }
                    }
                };
                if better {
                    best = Some((va, st));
                }
            }
        }
        (best, named)
    };

    // ---- ④a 协议锚点（ADR-0152）----
    //
    // 302 / 300 的协议对象每局只有 1~2 个；`ChangeStatusDn.sceneStatus@0x18` 就是当前那份，
    // `AllStateSyncDn.allStateSyncData@0x18 + 0x48` 是初始那份。把它们解出来的 status 放在
    // 候选最前面 —— 这是「按指针找」而不是「按形状猜」。
    let mut proto_status: Vec<(usize, u64)> = Vec::new();
    // 先接上一拍缓存的协议对象：提示档没扫到它时，status 也不会掉
    if let Some((pa, pc, is_all)) = prev_proto {
        if let Some((sva, cls)) = status_from_proto(handle, pa, pc, is_all) {
            proto_status.push((sva, cls));
        }
    }
    for &(pva, _) in &probes.proto {
        if let Some(sv) = w::rd_u64(handle, pva + PROTO_STATUS_OFF) {
            if sv != 0 {
                let sva = sv as usize;
                let cls = w::rd_u64(handle, sva).unwrap_or(0);
                if is_status_class(handle, cls) && !proto_status.iter().any(|(a, _)| *a == sva) {
                    proto_status.push((sva, cls));
                }
            }
        }
    }
    for &(ava, _) in &probes.allstate {
        if let Some(sv) = w::rd_u64(handle, ava + ALLSTATE_STATUS_OFF) {
            if sv != 0 {
                let sva = sv as usize;
                let cls = w::rd_u64(handle, sva).unwrap_or(0);
                if is_status_class(handle, cls) && !proto_status.iter().any(|(a, _)| *a == sva) {
                    proto_status.push((sva, cls));
                }
            }
        }
    }

    // **先看协议锚点**：不依赖形状 / 链头，正常只有 1~2 个；选不到再走类指针桶（ADR-0149）、
    // 链上桶（ADR-0148）、最后按类名的全量候选。
    let (mut best_status, mut status_named) = pick_status(&proto_status, false);
    if best_status.is_none() {
        let (b, n) = pick_status(&probes.status_exact, false);
        best_status = b;
        status_named = n;
    }
    if best_status.is_none() {
        let (b, n) = pick_status(&probes.status_chain, false);
        best_status = b;
        status_named = n;
    }
    if best_status.is_none() {
        let (b, n) = pick_status(&probes.status, true);
        best_status = b;
        status_named = n;
    }
    // 选中的 status 是被哪个协议对象持有的（缓存下来，下趟 O(1) 读）
    let mut proto_pick: Option<(usize, u64)> = None;
    if let Some((sva, _)) = &best_status {
        if let Some((pa, pc, is_all)) = prev_proto {
            if status_from_proto(handle, pa, pc, is_all).map(|(a, _)| a) == Some(*sva) {
                proto_pick = Some((pa, pc));
            }
        }
        for &(pva, pcls) in &probes.proto {
            if w::rd_u64(handle, pva + PROTO_STATUS_OFF) == Some(*sva as u64) {
                proto_pick = Some((pva, pcls));
                break;
            }
        }
        if proto_pick.is_none() {
            for &(ava, acls) in &probes.allstate {
                if w::rd_u64(handle, ava + ALLSTATE_STATUS_OFF) == Some(*sva as u64) {
                    proto_pick = Some((ava, acls));
                    break;
                }
            }
        }
    }
    let (proto_addr, proto_class, proto_is_allstate) = match proto_pick {
        Some((pa, pc)) => (Some(pa), pc, !probes.proto.iter().any(|(a, _)| *a == pa)),
        None => (None, 0, false),
    };
    // 选出来了就把它的类指针记下来（下一次扫描起，「首字 == 它」的对象不设上限）
    if let Some((va, _)) = best_status {
        if let Some(cls) = w::rd_u64(handle, va) {
            if cls != 0 && w::class_name(handle, cls).as_deref() == Some("AutoChessBattleSceneStatus") {
                STATUS_CLASS.store(cls, Ordering::SeqCst);
            }
        }
    }
    if best_status.is_some() {
        // 学到的类指针落盘（ADR-0152）：HUD 重启后省掉一次按名字认
        save_classes(handle);
    }
    #[cfg(debug_assertions)]
    eprintln!(
        "[scan] 类候选：status={} 链={} 类={} 选中={}",
        probes.status.len(),
        probes.status_chain.len(),
        probes.status_exact.len(),
        best_status.is_some()
    );

    // 选型结果写进 `stat`（`[scan]` 的 `状态名= / 状态选=`）：状态对象没选出来时，
    // 这两个数直接区分「类名没对上」和「对上了但被闸门/tie-break 丢掉」
    stat.status_named = status_named;
    stat.status_pick = best_status.is_some();
    stat.status_pick_addr = best_status.as_ref().map(|(va, _)| *va).unwrap_or(0);

    // ---- ⑥ 自战回合状态（`SelfBattleRoundStatus`，ADR-0048）----
    //
    // 2026-11-23 这一族按**形状**试过：`total 1..3000` + 三个 List 指针 + `killed/escaped` 自洽
    // 在指针数组里同样成立，得到「7,115,659 个『类指针』候选」，全是噪声。
    // 所以现在先按形状**初筛**（每类最多留 8 个），再用**类名**收口（`pick_self_battle`）——
    // 同一遍扫堆里跟记录板的玩家对象一起挑（`record_candidates`），不额外扫一遍 5 GB。

    // ---- ⑤c 记录板的玩家对象（ADR-0047）+ 自战回合状态（ADR-0048）----
    //
    // 候选已经在那遍 `probes_in` 里一起收好了（ADR-0137）：这里只按类名收口，不再扫第二遍。
    let (runtime_c, self_c) = (probes.runtime, probes.selfb);
    let runtime_players = pick_runtime_players(handle, runtime_c);
    let self_battle = pick_self_battle(handle, self_c);
    // 场景 / 本局信息 / 根对象 / 服务端状态一个都没有 = 还没有本局身份（大厅或刚换局）。
    if scene.is_none() && center.is_none() && sd.is_none() && best_status.is_none() {
        return None;
    }

    let found = Found {
        status_addr: best_status.as_ref().map(|(va, _)| *va),
        status_class: best_status
            .as_ref()
            .and_then(|(va, _)| w::rd_u64(handle, *va))
            .unwrap_or(0),
        proto_addr,
        proto_class,
        proto_is_allstate,
        self_addr: self_battle.map(|(va, _)| va),
        self_class: self_battle.map(|(_, cls)| cls).unwrap_or(0),
        scene: scene.as_ref().map(|(_, _, s)| s.clone()),
        scene_addr: scene.as_ref().map(|(va, _, _)| *va),
        scene_class: scene.as_ref().map(|(_, cls, _)| *cls).unwrap_or(0),
        runtime_players,
        static_players,
        runtime_dict,
        runtime_dict_class: runtime_dict.and_then(|d| w::rd_u64(handle, d)).unwrap_or(0),
        battle_scene: sd,
        battle_scene_class: sd.and_then(|a| w::rd_u64(handle, a)).unwrap_or(0),
        center: center.as_ref().map(|(va, _, _)| *va),
        center_class: center.as_ref().map(|(_, cls, _)| *cls).unwrap_or(0),
    };

    // 下次「区域提示」：对象待过的区段（通常只有几个，几十 MB）
    let mut probe_addrs: Vec<usize> = Vec::new();
    if let Some(a) = found.status_addr {
        probe_addrs.push(a);
    }
    if let Some(a) = found.scene_addr {
        probe_addrs.push(a);
    }
    if let Some(a) = found.center {
        probe_addrs.push(a);
    }
    if let Some(a) = found.battle_scene {
        probe_addrs.push(a);
    }
    let hint = regions_of(&probe_addrs, all);
    Some((found, hint, strings, stat))
}

/// 扫一遍堆。`hint` 有值时**先只扫那几个区段**（快得多），没命中再退回全量。
///
/// 返回 `(结果, 提示区段, 字符串缓存)` —— 后两样都塞进 `Cache` 给下次用。
/// 把「上次对象待过的区段」向两边各放宽 `slack` 字节（夹到堆的范围里，重叠的合并）。
///
/// 为什么：换阶段 / 换回合时，场景对象与战场状态对象会**重新分配**，新地址往往就在老地址
/// 附近的堆段里 —— 先按放宽后的窗口扫一遍（几十 MB，百毫秒级），比全量那一遍（ADR-0137 起一遍堆）
/// 便宜两个数量级；扫不到再回退全量，正确性不受影响。
#[cfg(target_os = "windows")]
fn widen_regions(
    hint: &[(usize, usize)],
    slack: usize,
    all: &[(usize, usize)],
) -> Vec<(usize, usize)> {
    let (mut lo, mut hi) = (usize::MAX, 0usize);
    for &(start, len) in all {
        lo = lo.min(start);
        hi = hi.max(start + len);
    }
    if lo == usize::MAX {
        return hint.to_vec();
    }
    let mut out: Vec<(usize, usize)> = Vec::new();
    for &(start, len) in hint {
        let s = start.saturating_sub(slack).max(lo);
        let e = (start + len + slack).min(hi);
        if let Some(last) = out.last_mut() {
            let last_end = last.0 + last.1;
            if s <= last_end {
                last.1 = e.max(last_end) - last.0;
                continue;
            }
        }
        out.push((s, e - s));
    }
    out
}

/// 提示档 / 放宽档的结果够不够用（纯函数，单测直接对拍；ADR-0150）。
///
/// 有本局身份就算命中；**这一趟是为「没扫到服务端状态」来的，还必须带回状态对象** ——
/// 否则提示档会一直「命中」，把重扫锁在原地。
#[cfg(any(target_os = "windows", test))]
fn hint_enough(want_status: bool, has_status: bool, has_identity: bool) -> bool {
    has_identity && (!want_status || has_status)
}

#[cfg(target_os = "windows")]
fn scan(
    handle: w::Handle,
    // 元数据锚点（本局对象的一个类指针）与对局根对象：两者都由 worker 从上一轮缓存里带过来
    anchor: u64,
    prev_sd: Option<(usize, u64)>,
    // 上一轮认到的协议对象（地址 + 类指针 + 是不是 300）：status 直接 `[proto+off]`（ADR-0152）
    prev_proto: Option<(usize, u64, bool)>,
    // 字符串集合：`None` / 空 → 这一趟先在整个私有堆上收一次，收完写回（调用方把它留在缓存里）。
    // 收全之后跨扫描复用 —— 它是全局资源，只有在「连着两趟全量零命中」时才需要重收。
    cached_strings: &mut Option<std::sync::Arc<std::collections::HashSet<u64>>>,
    hint: Option<&[(usize, usize)]>,
    // 上一轮认到的 `AutoChessDataCenter`（地址 + 类指针）：增量扫时 `mode_` 字符串对象
    // 可能不在这一轮扫的区段里 → 锚点扫不到它，但对象本身还在。类名还对就沿用它。
    prev_center: Option<(usize, u64)>,
    // 允许回退全量吗：对局中对象刚重建的那几秒先只在提示窗口里找（0.1~0.3 s），
    // 全量那一档留给「真的搬到别处去了」（按字节算一遍堆，通常 1~2 s；见 worker 里 allow_full 的注释）
    allow_full: bool,
    // 这一趟是「没扫到服务端状态」引发的重扫吗（ADR-0150）：是的话，提示档**没带回状态就不算命中**，
    // 必须继续退到放宽 / 全量 —— 否则「提示里只有排期表」会让它每 10 s 原地重扫一次，永远不跑全量。
    want_status: bool,
    // 这一趟的成本写在这里（成功 / 扫空都写）：worker 用它做「全量扫时间闸」，也用它写 `[scan]` 行
    stat: &mut ScanStat,
) -> Option<ScanOk> {
    let all = w::regions(handle);
    let all_mb = all.iter().map(|(_, s)| *s as f64).sum::<f64>() / 1e6;
    // **字符串只在这一趟收一次**：以前每一档（提示 / 放宽 / 全量）各收一遍，
    // 集合为空时一趟 `scan()` 就是 3 遍全堆（ADR-0137）。
    let recollected = !cached_strings.as_ref().is_some_and(|s| !s.is_empty());
    if recollected {
        let v: std::collections::HashSet<u64> = for_each_chunk(handle, &all, strings_in)
            .into_iter()
            .collect();
        if v.is_empty() {
            *stat = ScanStat {
                pass: 1,
                segs: all.len(),
                mb: all_mb,
                ..ScanStat::default()
            };
            return None;
        }
        *cached_strings = Some(std::sync::Arc::new(v));
    }
    let strings = cached_strings.clone();
    // 提示区段里扫到了**过期的状态对象**（还在打、截止时刻却停在 5 分钟以前）。
    // 这种结果不能采用：`cache_invalid` 会拒，worker 拿同一份提示再扫又扫到它 ——
    // 「扫 → 拒 → 扫」空转，一次读数都推不出去（2026-11-29 08:03 实机 R8 之后 29 分钟）。
    // 所以记下来：哪怕 `allow_full` 是 false，也要全量再找一遍（一次性）。
    let mut saw_stale_status = false;
    // 提示档扫到了排期 / 场景、却没带回状态对象：这一趟必须退到全量（ADR-0150）。
    // 和 `allow_full` 并列 —— 时间闸说「3 s 内扫过全量」也照扫，因为提示档已经证明真身不在窗口里。
    let mut need_full = false;
    if let Some(h) = hint {
        if !h.is_empty() && h.len() < all.len() {
            // ① 原样提示：对象没挪窝时最快（几十毫秒）；
            // ② 放宽 24 MB 再试：换回合 / 换阶段后场景与状态会**重新分配**，新地址通常就在
            //    老地址旁边的堆段里（2026-11-24 实测：第 7 回合换阶段时状态换了地址，
            //    原样提示扫不到 → 每次都掉回全量，用户看到的「更新不及时」就是它）。
            let wide = widen_regions(h, 24 * 1024 * 1024, &all);
            for (label, scope) in [("提示", h.to_vec()), ("放宽 24 MB", wide)] {
                if scope.is_empty() {
                    continue;
                }
                let Some(mut r) = scan_scope(handle, &scope, &all, strings.clone(), prev_center, anchor, prev_sd, prev_proto, false) else {
                    continue;
                };
                r.3.segs = scope.len();
                *stat = r.3;
                if recollected {
                    stat.pass += 1;
                }
                // 状态对象过期 = 这一片区段里只剩旧的那份（这一回合客户端把它搬走了）。
                // 继续用更宽的窗口 / 全量去找真的那份。
                if r.0.status_addr.map(|va| status_is_stale(handle, va)).unwrap_or(false) {
                    saw_stale_status = true;
                    #[cfg(debug_assertions)]
                    eprintln!("[scan] {label}：状态对象已过期 → 再退一步");
                    continue;
                }
                // 只扫到半份对象（没有场景 / 状态 / 根对象 / 本局信息）= 不算命中 → 回退全量。
                let has_identity = r.0.scene_addr.is_some()
                    || r.0.status_addr.is_some()
                    || r.0.battle_scene.is_some()
                    || r.0.center.is_some();
                let has_status = r.0.status_addr.is_some();
                if want_status && !has_status {
                    need_full = true;
                    #[cfg(debug_assertions)]
                    eprintln!("[scan] {label}：没有服务端状态 → 必须退到全量");
                }
                if hint_enough(want_status, has_status, has_identity) {
                    #[cfg(debug_assertions)]
                    eprintln!(
                        "[scan] {label}命中：{} 段 / {:.1} MB（全量 {} 段）",
                        scope.len(),
                        scope.iter().map(|(_, s)| *s as f64).sum::<f64>() / 1e6,
                        all.len()
                    );
                    return Some(r);
                }
                #[cfg(debug_assertions)]
                eprintln!("[scan] {label}不够：身份={has_identity} → 再退一步");
            }
        }
    }
    if allow_full || saw_stale_status || need_full {
        // 全量这一档「跑没跑」要写进 `stat` —— 哪怕是扫空（`None`）：worker 的节流靠它，
        // 扫空了不记就等于「没有节流」，对着一个空堆连轴转（ADR-0137）。
        let got = scan_scope(handle, &all, &all, strings, prev_center, anchor, prev_sd, prev_proto, true);
        *stat = match got.as_ref() {
            Some(r) => r.3,
            None => ScanStat {
                // 扫空时拿不到候选那一遍的字节数，用区段总量当上界（日志里写明确口径）
                segs: all.len(),
                mb: all_mb,
                ..ScanStat::default()
            },
        };
        stat.full = true;
        if recollected {
            stat.pass += 1;
        }
        let mut r = got?;
        // 全量也只找到过期状态对象：要么对局真的结束了（结算 / 结束后对象会一直留着），
        // 要么它就在我们扫不到的地方。**丢掉状态继续用**（场景 / 链 / 排期表还在）：
        // 留着它只会让 `cache_invalid` 每拍都拒，看板整块冻住 —— 宁可按「没有服务端状态」走。
        if let Some(va) = r.0.status_addr {
            if status_is_stale(handle, va) {
                #[cfg(debug_assertions)]
                eprintln!("[scan] 全量也只有过期状态对象 → 丢掉状态、按链 / 场景继续");
                r.0.status_addr = None;
                r.0.status_class = 0;
            }
        }
        Some(r)
    } else {
        None
    }
}

/// 同一回合内按 `(key, kind, action)` 去重，重复时只数取大的（调用前必须已按这三项排序）。
#[cfg(target_os = "windows")]
fn dedupe_rounds(v: &mut Vec<LiveRound>) {
    let mut out: Vec<LiveRound> = Vec::with_capacity(v.len());
    for r in v.drain(..) {
        if let Some(prev) = out.last_mut() {
            if prev.key == r.key && prev.kind == r.kind && prev.action == r.action {
                prev.count = prev.count.max(r.count);
                continue;
            }
        }
        out.push(r);
    }
    *v = out;
}

#[cfg(target_os = "windows")]
mod w {
    use std::ffi::c_void;

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Memory::{
        VirtualQueryEx, MEMORY_BASIC_INFORMATION, MEM_COMMIT, MEM_PRIVATE, PAGE_GUARD,
        PAGE_NOACCESS,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ,
    };

    pub type Handle = HANDLE;

    /// 打开的游戏进程句柄（`Drop` 时关掉 —— 别让它跟着线程一起泄漏）。
    pub struct Proc {
        pub handle: HANDLE,
    }

    impl Drop for Proc {
        fn drop(&mut self) {
            unsafe { CloseHandle(self.handle) };
        }
    }

    /// 按进程名找 pid（不带 `.exe`）。用 `CreateToolhelp32Snapshot`：
    /// 反作弊挡得住「打开游戏进程」，挡不住进程表列举（`clients.rs` 也是这么拿的）。
    pub fn find_pid(name: &str) -> Option<u32> {
        find_pids(name).into_iter().next()
    }

    /// 同名的**全部** pid。游戏本体与启动器可能同名（见 `win.rs::game_pids` 的注释），
    /// 版本闸不能只认第一个 —— 认到启动器的目录就会误判成「版本不符」（ADR-0183 §3）。
    pub fn find_pids(name: &str) -> Vec<u32> {
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap.is_null() {
                return Vec::new();
            }
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            let mut out = Vec::new();
            if Process32FirstW(snap, &mut entry) != 0 {
                loop {
                    let len = entry
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.szExeFile.len());
                    let exe = String::from_utf16_lossy(&entry.szExeFile[..len]);
                    if exe.eq_ignore_ascii_case(name) || exe.eq_ignore_ascii_case(&format!("{name}.exe"))
                    {
                        out.push(entry.th32ProcessID);
                    }
                    if Process32NextW(snap, &mut entry) == 0 {
                        break;
                    }
                }
            }
            CloseHandle(snap);
            out
        }
    }

    /// 游戏 exe 的完整路径。**只要路径，不读游戏内存**（版本闸靠它定位安装目录，ADR-0183）。
    ///
    /// 用 `PROCESS_QUERY_LIMITED_INFORMATION`：对 High 完整性进程也够用（本进程是管理员）。
    pub fn exe_path(pid: u32) -> Option<std::path::PathBuf> {
        use windows_sys::Win32::System::Threading::{
            OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
            PROCESS_QUERY_LIMITED_INFORMATION,
        };
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h.is_null() {
                return None;
            }
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len);
            CloseHandle(h);
            if ok == 0 {
                return None;
            }
            Some(std::path::PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])))
        }
    }

    /// 以只读权限打开游戏进程。返回 `None` = 被拒（没提权 / 反作弊）。
    pub fn open(pid: u32) -> Option<Proc> {
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, 0, pid);
            if h.is_null() {
                None
            } else {
                Some(Proc { handle: h })
            }
        }
    }

    /// 堆区（已提交、非保留、`MEM_PRIVATE`、可读）：il2cpp 的对象都在这儿。
    ///
    /// 只扫 `MEM_PRIVATE` 是有意的：模块镜像（代码 / 只读数据）里不可能有 `enemyKey` 这种
    /// 运行时字符串对象，扫它纯属浪费（Python 版实测 6 MB/s → 只扫堆快 3 倍）。
    pub fn regions(h: HANDLE) -> Vec<(usize, usize)> {
        let mut out: Vec<(usize, usize)> = Vec::new();
        let mut addr: usize = 0;
        unsafe {
            loop {
                let mut mbi: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
                let n = VirtualQueryEx(
                    h,
                    addr as *const c_void,
                    &mut mbi,
                    std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
                );
                if n == 0 {
                    break;
                }
                let base = mbi.BaseAddress as usize;
                let size = mbi.RegionSize;
                if size == 0 {
                    break;
                }
                let readable = mbi.State == MEM_COMMIT
                    && (mbi.Protect & PAGE_GUARD) == 0
                    && mbi.Protect != PAGE_NOACCESS
                    && mbi.Type == MEM_PRIVATE;
                if readable {
                    out.push((base, size));
                }
                let next = base.saturating_add(size);
                if next <= addr || next > 0x7FFF_FFFF_FFFF {
                    break;
                }
                addr = next;
            }
        }
        out
    }

    /// 模块镜像区段（已提交、可读、`Type != MEM_PRIVATE`）。
    ///
    /// 为什么单列一个：`Il2CppClass` 对象与类名串都住在 `global-metadata.dat` 那片
    /// **映射进来的镜像**里，`regions()` 只看私有堆，按名字找类会一个都找不到（2026-11-25 探针）。
    /// 镜像总量通常几百 MB，按名字扫一遍是秒级；把它和 5 GB 私有堆分开，省掉一次全堆扫。
    pub fn regions_module(h: HANDLE) -> Vec<(usize, usize)> {
        let mut out: Vec<(usize, usize)> = Vec::new();
        let mut addr: usize = 0;
        unsafe {
            loop {
                let mut mbi: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
                let n = VirtualQueryEx(
                    h,
                    addr as *const c_void,
                    &mut mbi,
                    std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
                );
                if n == 0 {
                    break;
                }
                let base = mbi.BaseAddress as usize;
                let size = mbi.RegionSize;
                if size == 0 {
                    break;
                }
                let readable = mbi.State == MEM_COMMIT
                    && (mbi.Protect & PAGE_GUARD) == 0
                    && mbi.Protect != PAGE_NOACCESS
                    && mbi.Type != MEM_PRIVATE;
                if readable {
                    out.push((base, size));
                }
                let next = base.saturating_add(size);
                if next <= addr || next > 0x7FFF_FFFF_FFFF {
                    break;
                }
                addr = next;
            }
        }
        out
    }

    pub fn read(h: HANDLE, va: usize, buf: &mut [u8]) -> Option<usize> {
        let mut got: usize = 0;
        let ok = unsafe {
            ReadProcessMemory(
                h,
                va as *const c_void,
                buf.as_mut_ptr() as *mut c_void,
                buf.len(),
                &mut got,
            )
        };
        if ok == 0 || got == 0 {
            None
        } else {
            Some(got)
        }
    }

    /// 读一个 il2cpp `String`（字符数据在对象 `+20` 处，UTF-16LE、以 0 结尾）。
    pub fn decode_string(h: HANDLE, str_va: u64, buf: &mut [u8]) -> Option<String> {
        // 地址先夹范围再做加法：`str_va` 可能是从对象字段里读出来的垃圾值（近 usize::MAX），
        // 直接 `as usize + 0x14` 会 panic —— 2026-11-25 23:3x 的普查就是这么崩的。
        if !(0x1_0000..0x8000_0000_0000).contains(&str_va) {
            return None;
        }
        let start = (str_va as usize).checked_add(super::STR_HEADER as usize)?;
        let got = read(h, start, buf)?;
        let mut out = String::new();
        let mut i = 0usize;
        while i + 1 < got {
            let ch = u16::from_le_bytes([buf[i], buf[i + 1]]);
            if ch == 0 {
                break;
            }
            i += 2;
            out.push(char::from_u32(ch as u32).unwrap_or('?'));
        }
        if out.is_empty() {
            None
        } else {
            Some(out)
        }
    }

    /// 读 `Il2CppClass::name`：`image@0x00 gc_desc@0x08 **name@0x10**(const char*) namespaze@0x18`。
    ///
    /// 这是**确认「这个对象到底是什么类」**的唯一可靠手段：堆里到处是长得像的对象，
    /// 只看字段形状会挑错（ADR-0043）。名字在元数据里是 ASCII，读完还要验一遍可打印字符 ——
    /// 类指针本身可能是垃圾，跟着它读到的「名字」也就可能是任意字节。
    pub fn class_name(h: HANDLE, cls: u64) -> Option<String> {
        if cls == 0 || !(0x1_0000..0x8000_0000_0000).contains(&cls) || cls & 7 != 0 {
            return None;
        }
        let name_ptr = rd_u64(h, cls as usize + 0x10)?;
        if name_ptr == 0 || !(0x1_0000..0x8000_0000_0000).contains(&name_ptr) {
            return None;
        }
        let mut nb = [0u8; 128];
        let got = read(h, name_ptr as usize, &mut nb)?;
        let end = nb[..got].iter().position(|&c| c == 0)?;
        if end == 0 || !nb[..end].iter().all(|&c| (0x20..0x7f).contains(&c)) {
            return None;
        }
        Some(String::from_utf8_lossy(&nb[..end]).to_string())
    }

    pub fn rd_i32(h: HANDLE, va: usize) -> Option<i32> {
        let mut b = [0u8; 4];
        let got = read(h, va, &mut b)?;
        if got < 4 {
            return None;
        }
        Some(i32::from_le_bytes(b))
    }

    /// 读 4 字节 float（`BattleController.m_realPlayTime` 这类）。
    pub fn rd_f32(h: HANDLE, va: usize) -> Option<f32> {
        rd_i32(h, va).map(|v| f32::from_bits(v as u32))
    }

    pub fn rd_u64(h: HANDLE, va: usize) -> Option<u64> {
        let mut b = [0u8; 8];
        let got = read(h, va, &mut b)?;
        if got < 8 {
            return None;
        }
        Some(u64::from_le_bytes(b))
    }

    pub fn rd_i64(h: HANDLE, va: usize) -> Option<i64> {
        rd_u64(h, va).map(|v| v as i64)
    }
}

/// 真实进程内存 → `memread::MemSource`（ADR-0212）：List / Dictionary 读取器的活适配器。
#[cfg(target_os = "windows")]
struct LiveMem(w::Handle);

#[cfg(target_os = "windows")]
impl crate::memread::MemSource for LiveMem {
    fn read(&self, addr: usize, buf: &mut [u8]) -> Option<usize> {
        w::read(self.0, addr, buf)
    }
    fn string(&self, va: u64) -> Option<String> {
        read_str(self.0, va)
    }
}

// ---------------------------------------------------------------------------
// 探针 P0：`BattleController` 的静态单例（2026-11-25）
// ---------------------------------------------------------------------------
//
// 要回答一个问题：**能不能不扫 5 GB 堆，直接拿到当前这一局的 `BattleController`？**
// （见 `docs/research/第三方项目_ArkFramework与Arknights_timer_可用性.md` §4.1 / §8-1）
//
// 依据是 Arknights_timer 在 Android 2.7.51 上的实测（`battle_lifecycle.py::_slot`）：
//   klass(BattleController) + 0x58 → `Il2CppClass.parent`（= `SingletonMonoBehaviour<BattleController>`）
//   parent + 0xB8                  → 静态字段块（`static_fields`），读 8 字节 = `s_instance`
// 本仓库 旧版取证资料 侧证：`SingletonMonoBehaviour<T>` 的 `protected static T s_instance;` 静态偏移就是 0x0。
//
// PC 客户端的 `Il2CppClass` 布局未必与 Android 相同（0xB8 vs 0xC0），所以这里**不写死 0xB8**：
// 把 parent 结构里 0x80 起的每个 8 字节槽按两种假设试一遍 ——
//   H1 槽里直接是实例；H2 槽是 `static_fields` 指针、`+0` 处才是实例 ——
// 命中判据只有一条：**候选对象的 klass 指针 == BattleController 的 `Il2CppClass`**（8 字节精确比较，
// 不是形状猜测）。扫不到再退回全堆找实例，至少证明「类认对了、只是槽位不知道」。
//
// 只读：`VirtualQueryEx` + `ReadProcessMemory`，与正式链路同一条约束（ADR-0042 §8）。
#[cfg(target_os = "windows")]
pub fn probe_bc() -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    let t0 = Instant::now();
    let _ = writeln!(out, "elevated={}", elevated());
    let Some(pid) = w::find_pid(GAME_EXE) else {
        out.push_str("没找到 Arknights.exe\n");
        return out;
    };
    let Some(proc) = w::open(pid) else {
        let _ = writeln!(out, "OpenProcess 失败（pid={pid}）—— 要提权跑");
        return out;
    };
    let h = proc.handle;
    let _ = writeln!(out, "pid={pid}");

    let heap = w::regions(h);
    let images = w::regions_module(h);
    let mb = |v: &[(usize, usize)]| v.iter().map(|r| r.1).sum::<usize>() / (1024 * 1024);
    let _ = writeln!(
        out,
        "区段：镜像 {} 段 / {} MB；私有堆 {} 段 / {} MB",
        images.len(),
        mb(&images),
        heap.len(),
        mb(&heap)
    );

    // ① 找类。**注意**：这台机器上 il2cpp 的类名串不在镜像里 —— 2026-11-25 实测
    // 「镜像里名字串命中 0 个」，只有把私有堆也带上才找到 `BattleController`。
    // 所以这里一次扫到底（镜像 + 堆，约 3.6 GB，3~5 s），别再分两步。
    let t = Instant::now();
    let mut all = images.clone();
    all.extend_from_slice(&heap);
    let mut bc_needle = b"BattleController".to_vec();
    bc_needle.push(0);
    let bc_raw = ascii_hits(h, &all, &bc_needle).len();
    let mut classes = class_from_name_near(h, &all, "BattleController");
    classes.sort_unstable();
    let _ = writeln!(
        out,
        "\n① `BattleController` 的 Il2CppClass：{} 个候选（名字串命中 {bc_raw} 个，耗时 {} ms）",
        classes.len(),
        t.elapsed().as_millis()
    );
    if classes.is_empty() {
        out.push_str("   **类名串一个都没命中** —— metadata 可能被加密/压缩，这条路直接断\n");
        out.push_str(&format!("VERDICT static_slot=none classes=0 elapsed_ms={}\n", t0.elapsed().as_millis()));
        return out;
    }

    // 只留 namespace == Torappu.Battle 的（同名类不止一个）；一个都没有时退回全部候选。
    let mut scoped: Vec<u64> = Vec::new();
    for &cls in &classes {
        let ns = w::rd_u64(h, cls as usize + 0x18)
            .and_then(|p| read_cstr(h, p, 96))
            .unwrap_or_default();
        let par = w::rd_u64(h, cls as usize + 0x58).unwrap_or(0);
        let par_name = w::class_name(h, par).unwrap_or_default();
        let _ = writeln!(
            out,
            "   cls=0x{cls:X} namespace={ns:?} parent=0x{par:X}（{par_name}）"
        );
        if ns == "Torappu.Battle" {
            scoped.push(cls);
        }
    }
    if scoped.is_empty() {
        out.push_str("   **没有 namespace == `Torappu.Battle` 的候选**，退而把全部候选都试一遍\n");
        scoped = classes.clone();
    }

    // ② 静态槽扫描：每个候选的 parent 结构里，找「读出来是实例」的 8 字节槽。
    //
    // **每个候选都要过 `bc_score` 校验**，不能只看「形状像」：2026-11-25 首跑就上当 ——
    // `parent+0xB8` 是 `rgctx_data`，`data[0]` 正好是类型实参 `BattleController` 的类指针，
    // 于是 H2 判定「static_fields + 0 处是实例」并把它当成了 BC（state/unitManager 全是垃圾）。
    let mut hits: Vec<(usize, usize, u64, u64)> = Vec::new(); // (off, inst, cls, parent)
    let mut rejected = 0usize;
    for &cls in &scoped {
        let par = w::rd_u64(h, cls as usize + 0x58).unwrap_or(0);
        if par == 0 {
            continue;
        }
        // 0x300 而不是 0x180：`Il2CppClass` 的尺寸随 Unity 版本变，`static_fields` 可能被推到
        // 0x180 之后（本机 0x0B8 已证实不是它 —— 那一格是 `rgctx_data`）。
        let mut buf = [0u8; 0x300];
        let got = w::read(h, par as usize, &mut buf).unwrap_or(0).min(buf.len());
        if got < 0x100 {
            let _ = writeln!(out, "\n② parent 0x{par:X} 读不出结构（got={got}）");
            continue;
        }
        let _ = writeln!(out, "\n② parent 0x{par:X}：扫 0x80~0x{got:X} 的 8 字节槽");
        for off in (0x80..=got - 8).step_by(8) {
            let v = u64::from_le_bytes(buf[off..off + 8].try_into().unwrap());
            if v == 0 || !(0x1_0000..0x8000_0000_0000).contains(&v) || v & 7 != 0 {
                continue;
            }
            let Some(inner) = w::rd_u64(h, v as usize) else { continue };
            // H1 槽里直接是实例；H2 槽是 static_fields、+0 处是实例；
            // H3 槽是 `rgctx_data`、`data[-1]` 才是 static_fields（泛型类的静态字段走这条）。
            let h1 = inner == cls;
            let h2 = inner != 0 && w::rd_u64(h, inner as usize) == Some(cls);
            let sf = if off == 0xB8 && inner != 0 {
                w::rd_u64(h, (inner as usize).wrapping_sub(8)).unwrap_or(0)
            } else {
                0
            };
            let h3 = sf != 0 && w::rd_u64(h, sf as usize) == Some(cls);
            let cand = if h1 {
                Some((v as usize, "槽内直存"))
            } else if h2 {
                Some((inner as usize, "static_fields + 0"))
            } else if h3 {
                Some((w::rd_u64(h, sf as usize).unwrap_or(0) as usize, "rgctx[-1] + 0"))
            } else {
                None
            };
            if off == 0xB8 && inner != 0 {
                // 0xB8 是 rgctx 的话，`s_instance` 只可能在别处：把这块附近 9× 8 字节摊开，
                // 每格都按「当作 BC 对象」打一次分，下一轮就知道该去哪找。
                let _ = writeln!(out, "   0x0B8 指向 0x{inner:X}，附近 −0x20~+0x20 逐格按对象打分：");
                for d in (-0x20i64..=0x20).step_by(8) {
                    let a = (inner as i64 + d) as usize;
                    let wv = w::rd_u64(h, a).unwrap_or(0);
                    let sc = if (0x1_0000..0x8000_0000_0000).contains(&wv) && wv & 7 == 0 {
                        bc_score(h, wv as usize)
                    } else {
                        -1
                    };
                    let _ = writeln!(out, "     [{d:+#x}] 0x{wv:016X} 若作对象得分 {sc}/4");
                }
            }
            let Some((inst, how)) = cand else { continue };
            let sc = bc_score(h, inst);
            if sc < 2 {
                rejected += 1;
                let _ = writeln!(
                    out,
                    "   +0x{off:03X} → 0x{inst:X}（{how}）**得分 {sc}/4，丢弃**（不是 BC 本体）"
                );
                continue;
            }
            let _ = writeln!(out, "   +0x{off:03X} → 实例 0x{inst:X}（{how}，得分 {sc}/4）");
            if !hits.iter().any(|x| x.1 == inst) {
                hits.push((off, inst, cls, par));
            }
        }
    }
    if rejected > 0 {
        let _ = writeln!(out, "   （形状像但校验不过的槽：{rejected} 个）");
    }

    // ②d AutoChess 锚点：**与 BattleController 无关**。准备阶段（还没进战斗）没有 BC，
    //     但整局的数据模型（回合 / 模式 / 禁用盟约 / 本回合出场表）就在 `AutoChessGameManager` 上。
    let (ac_gm, ac_dc, ac_items) = probe_autochess_anchor(h, &all, &heap, &mut out);

    // ②f 校准：这几个类**一定**有实例（生产链路就在用），用来验证「扫不到」不是扫法的问题。
    //     如果它们也都是 0，那就是我们的实例扫描/偏移错了；只要有实例、而 BC 没有，
    //     就说明卫戍协议的对局里**根本没有 `Torappu.Battle.BattleController`**。
    for name in ["SceneGameData", "Scheduler", "UnitManager", "AutoChessBattleSceneData"] {
        let mut cs = class_from_name_near(h, &all, name);
        cs.sort_unstable();
        let mut line = format!("\n②f `{name}`：类候选 {}", cs.len());
        for cls in cs.iter().take(2) {
            let n = instances_of_class(h, &heap, *cls, 50_000).len();
            let ns = w::rd_u64(h, *cls as usize + 0x18)
                .and_then(|p| read_cstr(h, p, 96))
                .unwrap_or_default();
            line.push_str(&format!(" · 0x{cls:X}（{ns}）实例 {n}"));
        }
        let _ = writeln!(out, "{line}");
    }

    // ②g 阳性对照：`AutoChessDataCenter` 是**生产链路已经读到过**的对象（`dump_data_center`）。
    //     用它证明「按类名找类 → 堆里找出现类指针的槽 → 字段反证」这条路本身是通的；
    //     这条通、而 `BattleController` 一条都验不过，才能下「这个模式没有 BC」的结论。
    {
        let mut cs = class_from_name_near(h, &all, "AutoChessDataCenter");
        if cs.is_empty() {
            cs = class_from_name(h, &all, "AutoChessDataCenter");
        }
        cs.sort_unstable();
        let mut line = format!("\n②g `AutoChessDataCenter` 类候选 {}", cs.len());
        let mut ok = 0usize;
        let mut shown = 0usize;
        for cls in cs.iter().take(3) {
            let hits = instances_of_class(h, &heap, *cls, 50_000);
            line.push_str(&format!(" · 类 0x{cls:X} 命中 {}", hits.len()));
            for a in hits {
                let round = w::rd_i32(h, a + 0x38).unwrap_or(-1);
                let mode = w::rd_u64(h, a + 0x50)
                    .and_then(|p| read_str(h, p))
                    .unwrap_or_default();
                let bonds = w::rd_u64(h, a + 0x58).unwrap_or(0);
                let nb = list_items(h, bonds, 64).len();
                let good = mode.starts_with("mode_") && (0..=15).contains(&round);
                if good {
                    ok += 1;
                }
                if shown < 8 {
                    shown += 1;
                    line.push_str(&format!(
                        " · 0x{a:X} round={round} mode={mode:?} 盟约{nb} {}",
                        if good { "✓" } else { "✗" }
                    ));
                }
            }
        }
        line.push_str(&format!(" · 通过 {ok}"));
        let _ = writeln!(out, "{line}");
    }
    // 静态槽全不命中时还要再走两步：**把 parent 原始字打出来** + **在私有堆里找校验过的实例**。
    //
    // 为什么要校验：`instances_of_class` 匹配的是「某个 8 字节槽 == cls」，对象头只是其中一种，
    // 类表 / 泛型表里也会出现 cls（2026-11-25 首跑就遇到 4 个等距 0x58 的槽，明显不是 BC 本体）。
    // 所以按字段反证：`state ∈ 0..=3` 且 `Scheduler` / `LevelData` / `UnitManager` 三个指针的
    // 类名对得上 —— 得分 ≥ 2 才认。
    let mut heap_pick: Option<(usize, u64, u64)> = None; // (addr, cls, parent)
    if hits.is_empty() {
        let _ = writeln!(out, "\n② **所有候选的静态槽都没命中**");
        if let Some(&cls0) = scoped.first() {
            let par0 = w::rd_u64(h, cls0 as usize + 0x58).unwrap_or(0);
            if par0 != 0 {
                let mut b2 = [0u8; 0x180];
                let g2 = w::read(h, par0 as usize, &mut b2).unwrap_or(0).min(b2.len());
                let _ = writeln!(out, "\n②b parent 0x{par0:X} 原始字（0x80~0x{g2:X}，只列非零）：");
                for off in (0x80..=g2.saturating_sub(8)).step_by(8) {
                    let v = u64::from_le_bytes(b2[off..off + 8].try_into().unwrap());
                    if v == 0 {
                        continue;
                    }
                    let fw = w::rd_u64(h, v as usize).unwrap_or(0);
                    let fname = w::class_name(h, fw).unwrap_or_default();
                    let _ = writeln!(
                        out,
                        "   +0x{off:03X} = 0x{v:016X} → 首字 0x{fw:016X} 类={fname}"
                    );
                }
            }
            let found = instances_of_class(h, &heap, cls0, 50_000);
            let cname = |p: u64| -> String { w::class_name(h, p).unwrap_or_default() };
            let _ = writeln!(out, "\n②c 私有堆里出现 cls 的槽：{} 个（逐个按字段反证）", found.len());
            let mut best = (0i32, 0usize);
            let mut shown = 0usize;
            for &addr in &found {
                let st = w::rd_i32(h, addr + 0x220).unwrap_or(-1);
                let sch = w::rd_u64(h, addr + 0x30).unwrap_or(0);
                let lv = w::rd_u64(h, addr + 0x158).unwrap_or(0);
                let um = w::rd_u64(h, addr + 0x2B8).unwrap_or(0);
                let score = (0..=3).contains(&st) as i32
                    + (cname(sch) == "Scheduler") as i32
                    + (cname(lv) == "LevelData") as i32
                    + (cname(um) == "UnitManager") as i32;
                if score > best.0 {
                    best = (score, addr);
                }
                if shown < 12 || score >= 2 {
                    shown += 1;
                    let _ = writeln!(
                        out,
                        "   0x{addr:X} state={st} scheduler={} levelData={} unitManager={} → 得分 {score}/4",
                        cname(sch),
                        cname(lv),
                        cname(um)
                    );
                }
            }
            if found.len() > shown {
                let _ = writeln!(out, "   …… 其余 {} 条（得分 0）省略", found.len() - shown);
            }
            if best.0 >= 2 {
                heap_pick = Some((best.1, cls0, par0));
                let _ = writeln!(out, "   → 选 0x{:X}（得分 {}/4）", best.1, best.0);
            } else {
                out.push_str("   → 没有一个候选像 BC 本体（得分都 < 2）\n");
            }
        }
    }

    // 优先 0xB8（Android 实测），否则取第一个命中；静态槽全空时用堆里校验出来的那个。
    hits.sort_by_key(|x| if x.0 == 0xB8 { 0usize } else { 1usize });
    let (slot_off, bc, bc_cls, par) = if let Some(&(o, i, c, p)) = hits.first() {
        (o, i, c, p)
    } else if let Some((i, c, p)) = heap_pick {
        (0usize, i, c, p)
    } else {
        let _ = writeln!(
            out,
            "VERDICT static_slot=none classes={} validated=0 ac_gm=0x{ac_gm:X} ac_dataCenter={} ac_previewItems={ac_items} elapsed_ms={}",
            classes.len(),
            if ac_dc == 0 { "no" } else { "yes" },
            t0.elapsed().as_millis()
        );
        return out;
    };
    let cn = |p: u64| -> String { w::class_name(h, p).unwrap_or_default() };

    // ③ 实例本身：状态机 / 三个关键指针（全部按 旧版取证资料 的 PC 偏移）。
    let state = w::rd_i32(h, bc + 0x220).unwrap_or(-1);
    let speed = w::rd_i32(h, bc + 0x228).unwrap_or(-1);
    let play = rd_f32(h, bc + 0x284).unwrap_or(f32::NAN);
    let sch = w::rd_u64(h, bc + 0x30).unwrap_or(0);
    let lv = w::rd_u64(h, bc + 0x158).unwrap_or(0);
    let lg = w::rd_u64(h, bc + 0xD8).unwrap_or(0);
    let um = w::rd_u64(h, bc + 0x2B8).unwrap_or(0);
    let modules = w::rd_u64(h, bc + 0x58).unwrap_or(0);
    let mode = w::rd_u64(h, bc + 0x170).unwrap_or(0);
    let src = if slot_off == 0 {
        "来源：私有堆（静态槽没命中）".to_string()
    } else {
        format!("slot +0x{slot_off:03X}")
    };
    let _ = writeln!(
        out,
        "\n③ 实例 0x{bc:X}（类 0x{bc_cls:X}，parent 0x{par:X}，{src}）"
    );
    let _ = writeln!(
        out,
        "   m_state@0x220 = {state}（2 = Running、3 = Finished，ArkFramework 口径）"
    );
    let _ = writeln!(out, "   m_speedLevel@0x228 = {speed}   m_realPlayTime@0x284 = {play:.2} s");
    let _ = writeln!(out, "   _scheduler@0x30   0x{sch:X}  {}", cn(sch));
    let _ = writeln!(out, "   m_levelData@0x158 0x{lv:X}  {}", cn(lv));
    let _ = writeln!(out, "   m_logger@0xD8     0x{lg:X}  {}", cn(lg));
    let _ = writeln!(out, "   unitManager@0x2B8 0x{um:X}  {}", cn(um));
    let _ = writeln!(out, "   m_modules@0x58    0x{modules:X}  （List<IBattleModule>）");
    let _ = writeln!(out, "   m_gameMode@0x170  0x{mode:X}  {}", cn(mode));
    if sch == 0 || um == 0 {
        out.push_str("   ⚠️ 调度器或单位管理器为空 —— 可能不在战斗里（或偏移对不上）\n");
    }

    // ④ 单位管理器：UnorderedArray<Unit>（items@0x10 / itemMap@0x18 / count@0x20）。
    let mut enemies = 0usize;
    if um != 0 {
        let uma = um as usize;
        let arr = w::rd_u64(h, uma + 0x10).unwrap_or(0);
        let n = w::rd_i32(h, uma + 0x20).unwrap_or(0);
        // 只数只在合法区间内才认（复用池 / 旧对象会给垃圾值，ADR-0042 §「×16777216」那条）
        enemies = if (0..=4096).contains(&n) { n as usize } else { 0 };
        let _ = writeln!(
            out,
            "\n④ UnitManager 0x{um:X}：enemies 数组 0x{arr:X}，count = {n}"
        );
        if arr != 0 && (0..=4096).contains(&n) {
            for i in 0..(n as usize).min(8) {
                let Some(unit) = w::rd_u64(h, arr as usize + 0x20 + i * 8) else { continue };
                if unit == 0 {
                    continue;
                }
                let ua = unit as usize;
                let id = w::rd_u64(h, ua + 0x148)
                    .and_then(|p| read_str(h, p))
                    .unwrap_or_default();
                let hp = w::rd_i64(h, ua + 0x40).map(fixed_to_f64).unwrap_or(f64::NAN);
                let sm = w::rd_u64(h, ua + 0x38).unwrap_or(0);
                let _ = writeln!(
                    out,
                    "   [{i}] 0x{unit:X} 类={} id={id:?} hp={hp:.1} stateMachine={}",
                    cn(unit),
                    cn(sm)
                );
            }
        }
    }

    // ⑤ 调度器 / 日志：已生成数、托管波次、动作队列、伤害账。
    if sch != 0 {
        let sa = sch as usize;
        let spawned = w::rd_i32(h, sa + 0x24).unwrap_or(-1);
        let managed = list_items(h, sch + 0xC0, 64).len();
        let queue = list_items(h, sch + 0xB8, 64).len();
        let _ = writeln!(
            out,
            "   Scheduler 0x{sch:X}：已生成 {spawned} · 托管波次敌人 {managed} · 动作队列 {queue}"
        );
    }
    if lv != 0 {
        let waves = w::rd_u64(h, lv as usize + 0x80).unwrap_or(0);
        let wn = if waves == 0 { -1 } else { w::rd_i32(h, waves as usize + 0x18).unwrap_or(-1) };
        let _ = writeln!(out, "   LevelData.waves@0x80 数组 0x{waves:X}（{wn} 波）");
    }
    if lg != 0 {
        let la = lg as usize;
        let stats = w::rd_u64(h, la + 0x30).unwrap_or(0);
        let total = if stats == 0 { f32::NAN } else { rd_f32(h, stats as usize + 0x20).unwrap_or(f32::NAN) };
        let snap_list = if stats == 0 { 0 } else { w::rd_u64(h, stats as usize + 0x40).unwrap_or(0) };
        let snaps = if snap_list == 0 { -1 } else { w::rd_i32(h, snap_list as usize + 0x18).unwrap_or(-1) };
        let logs = w::rd_u64(h, la + 0x20).unwrap_or(0);
        let logn = if logs == 0 { -1 } else { w::rd_i32(h, logs as usize + 0x18).unwrap_or(-1) };
        let _ = writeln!(
            out,
            "   BattleLogger 0x{lg:X}：m_stats 0x{stats:X}（outputDamageTotal = {total:.0}，快照 {snaps} 条）· m_logs {logn} 条"
        );
    }

    // ⑥ 模块表：卫戍协议的 `AutoChessGameManager` 如果注册成模块，这里能直接看到它 ——
    //    看到就能读 `dataCenter@0x40` 与 `enemyPreviewer@0x88`（现构建；旧 dump 0x38 / 0x80）。
    let mut auto_chess = String::new();
    let mut gm = 0u64;
    if modules != 0 {
        let list = list_items(h, modules, 32);
        let _ = writeln!(out, "\n⑤ m_modules：{} 个", list.len());
        for m in &list {
            let name = cn(*m);
            let _ = writeln!(out, "   - 0x{m:X} {name}");
            if name.contains("AutoChess") {
                if auto_chess.is_empty() {
                    auto_chess = name.clone();
                }
                if name.contains("AutoChessGameManager") {
                    gm = *m;
                }
            }
        }
    }

    // ⑦ AutoChessGameManager（若它出现在 m_modules 里）→ DataCenter / 预览管理器。
    let mut dc = 0u64;
    let mut preview_items = -1i32;
    if gm != 0 {
        let (d, n) = dump_autochess_manager(h, gm as usize, &mut out);
        dc = d;
        preview_items = n;
    } else {
        out.push_str("\n⑥ m_modules 里没有 AutoChessGameManager（⑦ 另按类名找一遍）\n");
    }

    // ⑧ AutoChess 锚点已在 ②d 探过（准备阶段没有 BC 也能读到 dataCenter / previewer）。
    //    模块表那条路只做交叉验证：同一个 manager 就别重复打了。
    if gm != 0 && gm as usize != ac_gm {
        let _ = writeln!(out, "\n⑥ m_modules 里还有一个 AutoChessGameManager 0x{gm:X}：");
        let _ = dump_autochess_manager(h, gm as usize, &mut out);
    }

    let verdict = format!(
        "VERDICT static_slot=+0x{slot_off:03X} from={} bc=0x{bc:X} state={state} unitManager={} enemies={enemies} scheduler={} gameMode={} autochess_module={} dataCenter={} previewItems={preview_items} ac_gm=0x{ac_gm:X} ac_dataCenter={} ac_previewItems={ac_items} elapsed_ms={}",
        if slot_off == 0 {
            "heap"
        } else if slot_off == 0xB8 {
            "0xB8"
        } else {
            "scan"
        },
        if um == 0 { "no" } else { "yes" },
        if sch == 0 { "no" } else { "yes" },
        if cn(mode).is_empty() { "-".to_string() } else { cn(mode) },
        if auto_chess.is_empty() { "-".to_string() } else { auto_chess },
        if dc == 0 { "no" } else { "yes" },
        if ac_dc == 0 { "no" } else { "yes" },
        t0.elapsed().as_millis()
    );
    let _ = writeln!(out, "\n{verdict}");
    out
}

/// 一次扫描里同时找**多个类名串**（ASCII + NUL）。返回 `(名字, 串地址)`。
///
/// 为什么要有它：`probe_battle_census` 之前是「每个类名扫一遍堆」，8 个类就是 8 遍 5 GB
/// （1~2 分钟）—— 等它准备好，战斗已经打完了。这里一遍扫完。
#[cfg(target_os = "windows")]
fn ascii_hits_multi(
    h: w::Handle,
    part: &[(usize, usize)],
    names: &[&'static str],
) -> Vec<(&'static str, u64)> {
    use std::collections::HashMap;
    let owned: Vec<Vec<u8>> = names
        .iter()
        .map(|n| {
            let mut v = n.as_bytes().to_vec();
            v.push(0);
            v
        })
        .collect();
    let mut by_first: HashMap<u8, Vec<(&'static str, &[u8])>> = HashMap::new();
    for (i, n) in names.iter().enumerate() {
        by_first
            .entry(owned[i][0])
            .or_default()
            .push((n, owned[i].as_slice()));
    }
    let mut out: Vec<(&'static str, u64)> = Vec::new();
    for v in for_each_chunk(h, part, |hh, p| {
        let mut buf = vec![0u8; CHUNK];
        let mut v: Vec<(&'static str, u64)> = Vec::new();
        for &(base, size) in p {
            let mut off = 0usize;
            while off < size {
                let n = CHUNK.min(size - off);
                let Some(got) = w::read(hh, base + off, &mut buf[..n]) else {
                    off += n;
                    continue;
                };
                let mut i = 0usize;
                while i < got {
                    if let Some(cands) = by_first.get(&buf[i]) {
                        for (name, needle) in cands {
                            let end = i + needle.len();
                            if end <= got && &buf[i..end] == *needle {
                                v.push((name, (base + off + i) as u64));
                            }
                        }
                    }
                    i += 1;
                }
                off += n;
            }
        }
        v
    }) {
        out.push(v);
    }
    out
}

/// 名字串 → 类指针：一次「槽扫描」把所有名字串一起处理（`cls = 槽 − 0x10`，再核 `cls+0x10`）。
#[cfg(target_os = "windows")]
fn classes_from_name_hits(
    h: w::Handle,
    part: &[(usize, usize)],
    hits: &[(&'static str, u64)],
) -> Vec<(&'static str, u64)> {
    use std::collections::{HashMap, HashSet};
    let mut by_str: HashMap<u64, &'static str> = HashMap::new();
    for (n, va) in hits {
        by_str.entry(*va).or_insert(*n);
    }
    let set: HashSet<u64> = by_str.keys().copied().collect();
    let mut out: Vec<(&'static str, u64)> = Vec::new();
    for v in for_each_chunk(h, part, |hh, p| {
        let mut buf = vec![0u8; CHUNK];
        let mut v: Vec<u64> = Vec::new();
        for &(base, size) in p {
            let mut off = 0usize;
            while off + 8 <= size {
                let n = (CHUNK.min(size - off)) & !7;
                if n == 0 {
                    break;
                }
                let Some(got) = w::read(hh, base + off, &mut buf[..n]) else {
                    off += n;
                    continue;
                };
                let got = got & !7;
                let mut q = 0usize;
                while q < got {
                    let w0 = u64::from_le_bytes(buf[q..q + 8].try_into().unwrap());
                    if set.contains(&w0) {
                        v.push((base + off + q) as u64);
                    }
                    q += 8;
                }
                off += n;
            }
        }
        v
    }) {
        // `for_each_chunk` 会拍平，这里拿到的是单个槽地址
        let slot = v;
        let Some(cls) = slot.checked_sub(0x10) else { continue };
        if let Some(name) = w::rd_u64(h, cls as usize + 0x10).and_then(|s| by_str.get(&s).copied()) {
            if !out.iter().any(|(n, c)| *n == name && *c == cls) {
                out.push((name, cls));
            }
        }
    }
    out
}
///
/// 为什么不一个个找：`probe_battle_census` 每拍要看好几个类，逐个类扫一遍堆 =
/// 4 类 × 2.5 s，战斗只有几十秒，根本等不起。这里把类指针塞进 `HashSet`，一次扫完。
#[cfg(target_os = "windows")]
fn instances_of_classes(
    h: w::Handle,
    part: &[(usize, usize)],
    set: &std::collections::HashSet<u64>,
    max: usize,
) -> Vec<(u64, usize)> {
    let mut out: Vec<(u64, usize)> = Vec::new();
    for v in for_each_chunk(h, part, |hh, p| {
        let mut buf = vec![0u8; CHUNK];
        let mut v: Vec<(u64, usize)> = Vec::new();
        for &(base, size) in p {
            let mut off = 0usize;
            while off + 8 <= size {
                let n = (CHUNK.min(size - off)) & !7;
                if n == 0 {
                    break;
                }
                let Some(got) = w::read(hh, base + off, &mut buf[..n]) else {
                    off += n;
                    continue;
                };
                let got = got & !7;
                let mut q = 0usize;
                while q < got {
                    let w0 = u64::from_le_bytes(buf[q..q + 8].try_into().unwrap());
                    if set.contains(&w0) {
                        v.push((w0, base + off + q));
                    }
                    q += 8;
                }
                off += n;
            }
        }
        v
    }) {
        if out.len() < max {
            out.push(v);
        }
    }
    out.truncate(max);
    out
}

/// **战斗层人口普查**：在一局战斗里，把「这一拍到底有哪些战斗类活着」一次看清。
///
/// 为什么要它：`BattleController` 单点探测已经两次跑空（571 轮）。与其继续赌某一个类，
/// 不如把候选一起盯：`BattleController` / `Scheduler` / `UnitManager` / `BattleLogger` / `Enemy`。
/// 只要其中任何一个**验过**出现，就说明有没有战斗层、以及它长什么样。
#[cfg(target_os = "windows")]
pub fn probe_battle_census(secs: u64) -> String {
    use std::collections::HashSet;
    use std::fmt::Write as _;
    let mut out = String::new();
    let Some(pid) = w::find_pid(GAME_EXE) else {
        return "没找到 Arknights.exe\n".into();
    };
    let Some(proc) = w::open(pid) else {
        return "打不开进程（要提权）\n".into();
    };
    let h = proc.handle;
    let mut all = w::regions_module(h);
    all.extend_from_slice(&w::regions(h));
    let _ = writeln!(out, "elevated={} pid={pid} 普查 {secs}s", elevated());

    // 名字 → 类指针。**两级查找**：先 ±64 MB 窄扫，找不到再全量扫（`UnitManager` /
    // `BattleLogger` / `Enemy` 在第一版的窄扫里全是 0 个候选，等于根本没盯上它们）。
    let names = [
        "BattleController",
        "Scheduler",
        "UnitManager",
        "BattleLogger",
        "Enemy",
        "AutoChessGameManager",
        "AutoChessDataCenter",
        "AutoChessEnemyPreviewManager",
    ];
    let mut kinds: Vec<(&str, u64)> = Vec::new();
    for name in names {
        let mut cs = class_from_name_near(h, &all, name);
        if cs.is_empty() {
            cs = class_from_name(h, &all, name);
        }
        cs.sort_unstable();
        let mut pick = 0u64;
        let mut best_ns = String::new();
        for &c in cs.iter().take(8) {
            let ns = w::rd_u64(h, c as usize + 0x18)
                .and_then(|p| read_cstr(h, p, 128))
                .unwrap_or_default();
            if ns.starts_with("Torappu") {
                pick = c;
                best_ns = ns;
                break;
            }
        }
        if pick == 0 && !cs.is_empty() {
            pick = cs[0];
        }
        let _ = writeln!(out, "  {name} → 0x{pick:X}（{best_ns}，候选 {}）", cs.len());
        if pick != 0 {
            kinds.push((name, pick));
        }
    }
    let set: HashSet<u64> = kinds.iter().map(|k| k.1).collect();
    if set.is_empty() {
        out.push_str("一个类都没找到\n");
        return out;
    }

    let start = Instant::now();
    let mut passes = 0usize;
    while start.elapsed().as_secs() < secs {
        passes += 1;
        let heap = w::regions(h);
        let hits = instances_of_classes(h, &heap, &set, 200_000);
        let mut lines: Vec<String> = Vec::new();
        for (cls, addr) in &hits {
            let name = kinds
                .iter()
                .find(|k| k.1 == *cls)
                .map(|k| k.0)
                .unwrap_or("?");
            let a = *addr;
            match name {
                "BattleController" => {
                    let sc = bc_score(h, a);
                    if sc >= 2 {
                        lines.push(format!("BC 0x{a:X} 得分 {sc}/4"));
                    }
                }
                "Scheduler" => {
                    let bc = w::rd_u64(h, a + 0x130).unwrap_or(0);
                    let bn = w::rd_u64(h, bc as usize)
                        .and_then(|c| w::class_name(h, c))
                        .unwrap_or_default();
                    let sp = w::rd_i32(h, a + 0x24).unwrap_or(-1);
                    // 只认「battleController 真的是 BC」——第一版把 `已生成 ∈ 0..10000` 也当通过，
                    // 于是元数据里几百个假槽全被打印出来（2026-11-25 23:2x 的日志噪音）。
                    if bn == "BattleController" {
                        lines.push(format!("Scheduler 0x{a:X} 已生成={sp} battleController=0x{bc:X}"));
                    }
                }
                "AutoChessGameManager" => {
                    let dc = w::rd_u64(h, a + 0x38).unwrap_or(0);
                    let pv = w::rd_u64(h, a + 0x80).unwrap_or(0);
                    let dcn = w::rd_u64(h, dc as usize)
                        .and_then(|c| w::class_name(h, c))
                        .unwrap_or_default();
                    let pvn = w::rd_u64(h, pv as usize)
                        .and_then(|c| w::class_name(h, c))
                        .unwrap_or_default();
                    if dcn == "AutoChessDataCenter" || pvn == "AutoChessEnemyPreviewManager" {
                        lines.push(format!(
                            "AutoChessGameManager 0x{a:X} dataCenter={dcn} previewer={pvn}"
                        ));
                    }
                }
                "AutoChessDataCenter" => {
                    let round = w::rd_i32(h, a + 0x38).unwrap_or(-1);
                    let mode = w::rd_u64(h, a + 0x50)
                        .and_then(|p| read_str(h, p))
                        .unwrap_or_default();
                    let bonds = w::rd_u64(h, a + 0x58).unwrap_or(0);
                    let nb = list_items(h, bonds, 64).len();
                    if mode.starts_with("mode_") && (0..=15).contains(&round) {
                        lines.push(format!("DataCenter 0x{a:X} round={round} mode={mode} 盟约{nb}"));
                    }
                }
                "AutoChessEnemyPreviewManager" => {
                    let list = w::rd_u64(h, a + 0x30).unwrap_or(0);
                    let n = if list == 0 {
                        -1
                    } else {
                        w::rd_i32(h, list as usize + 0x18).unwrap_or(-1)
                    };
                    if (0..=512).contains(&n) {
                        lines.push(format!("Previewer 0x{a:X} 预览敌人 {n} 条"));
                    }
                }
                "UnitManager" => {
                    let n = w::rd_i32(h, a + 0x20).unwrap_or(-1);
                    if (0..=4096).contains(&n) {
                        lines.push(format!("UnitManager 0x{a:X} enemies count={n}"));
                    }
                }
                "BattleLogger" => {
                    let bc = w::rd_u64(h, a + 0x18).unwrap_or(0);
                    let bn = w::rd_u64(h, bc as usize)
                        .and_then(|c| w::class_name(h, c))
                        .unwrap_or_default();
                    if bn == "BattleController" {
                        lines.push(format!("BattleLogger 0x{a:X} m_controller=0x{bc:X}"));
                    }
                }
                "Enemy" => {
                    let id = w::rd_u64(h, a + 0x148)
                        .and_then(|p| read_str(h, p))
                        .unwrap_or_default();
                    if id.starts_with("enemy_") {
                        let hp = w::rd_i64(h, a + 0x40).map(fixed_to_f64).unwrap_or(f64::NAN);
                        lines.push(format!("Enemy 0x{a:X} {id} hp={hp:.0}"));
                    }
                }
                _ => {}
            }
        }
        if !lines.is_empty() {
            let _ = writeln!(
                out,
                "\n[+{:>5.1}s] 命中 {}（验过 {} 条）",
                start.elapsed().as_secs_f32(),
                hits.len(),
                lines.len()
            );
            for l in lines.iter().take(12) {
                let _ = writeln!(out, "   {l}");
            }
            if lines.len() > 12 {
                let _ = writeln!(out, "   …… 其余 {} 条省略", lines.len() - 12);
            }
        } else if passes % 3 == 0 {
            let _ = writeln!(
                out,
                "[+{:>5.1}s] 没有一条验过（{} 个槽候选，扫了 {passes} 轮）",
                start.elapsed().as_secs_f32(),
                hits.len()
            );
        }
        std::thread::sleep(Duration::from_millis(120));
    }
    let _ = writeln!(out, "\n结束：{passes} 轮");
    out
}

/// 阶段枚举 → 人话。**抄自 dump**（`AutoChessGameStateType`，TypeDefIndex 1566）：
///
/// ```text
/// 0 NONE        1 LOADING      2 SP_PREPARE   3 PREPARE
/// 4 BATTLE      5 HELP_BATTLE  6 BOSS_BATTLE  7 SETTLE      8 END      9 PAUSE
/// 100 BATTLE_WAITING   101 BOSS_PREPARE_WAITING   102 PREPARE_RESTART
/// 103 SP_PREPARE_RESTART   104 BOSS_BATTLE_RESTART
/// ```
///
/// 注意 **`5 = HELP_BATTLE` 是「联防」、`4 = BATTLE` 才是单队「作战」** —— 两者都要采。
#[cfg(target_os = "windows")]
fn phase_name(state: i32) -> &'static str {
    match state {
        0 => "NONE",
        1 => "LOADING",
        2 => "SP_PREPARE",
        3 => "PREPARE",
        4 => "作战 BATTLE",
        5 => "联防 HELP_BATTLE",
        6 => "Boss 战 BOSS_BATTLE",
        7 => "结算 SETTLE",
        8 => "END",
        9 => "暂停 PAUSE",
        100 => "等待作战 BATTLE_WAITING",
        101 => "等待 Boss 准备",
        102 => "准备重开",
        103 => "SP 准备重开",
        104 => "Boss 战重开",
        _ => "未知",
    }
}

/// 要采样的阶段：**作战 / 联防 / Boss 战 / 等待作战 / Boss 战重开 / 结算**。
///
/// 为什么不是只采联防：`4 = BATTLE`（单队作战）和 `5 = HELP_BATTLE`（联防）是两种不同的战斗，
/// 数据结构一样、但出怪与漏怪口径不同，都要抓样本；`7 = SETTLE` 要跟着采一小段，
/// 结算里才有击杀 / 漏怪的最终账。`9 = PAUSE` 不采（没有新数据），但阶段变化照常打日志。
#[cfg(target_os = "windows")]
fn phase_is_battle(state: i32) -> bool {
    matches!(state, 4 | 5 | 6 | 7 | 100 | 104)
}

/// 四维校准状态：`Attributes` 在**敌人对象**上的偏移、`m_cachedData` 在 `Attributes` 上的偏移。
///
/// 为什么要运行时校准而不是写死：dump 给的 `Entity.m_attributes = 0xB0` 在这台机器上
/// 读出来是空的（730 条 Enemy 记录里 `attrs=` 全空），而 dump 与实机漂移已经出过好几次。
/// 所以第一只敌人出现时扫一遍候选偏移、按类名认 `Attributes`，认到了再找 `ObscuredFP` 数组。
#[cfg(target_os = "windows")]
#[derive(Default)]
struct AttrCal {
    /// 校准最多试 3 只**活着的**敌人（`hp > 0`）；残留/预置体没有属性链
    tries: u8,
    enemy_off: Option<usize>,
    arr_off: Option<usize>,
    /// `m_cachedData` 的字段偏移（第二个 `ObscuredFP[]`）。移速的全局加成只在最终值里，
    /// 所以 `move_speed` 必须读这一组；`m_rawData` 里的移速仍是图鉴原值。
    cached_off: Option<usize>,
    /// 本局已落盘的 `(首次出现回合, 敌人 id)`：同一对象的倍率由**它自己的生成回合**决定，
    /// 所以样本记的是「首次见到它的回合」，不是当前回合（2026-11-26 03:4x 的实测教训：
    /// 同一只「普通囚犯」在 r2 生成的那批是 1.44×，r4 生成的那批是 1.728×）。
    seen: std::collections::HashSet<(i32, String)>,
    /// 对象地址 → 首次见到的回合
    first: std::collections::HashMap<usize, i32>,
}

/// 把一条「活体敌人 × 当前回合」样本追加到 `BC_SAMPLE_FILE`（JSONL，跨局累积）。
///
/// 为什么要有它：单局里能抓到的活体样本太少（第四局只有 34 条），
/// 而拟合「生命/攻击随回合怎么涨」需要跨局、跨回合的散点。ps1 会把路径传进环境变量。
#[cfg(target_os = "windows")]
fn record_sample(
    round: i32,
    id: &str,
    hp: f64,
    mhp: f64,
    atk: f64,
    def: f64,
    res: f64,
    side: i32,
) {
    use std::io::Write as _;
    let Ok(path) = std::env::var("BC_SAMPLE_FILE") else { return };
    let line = format!(
        "{{\"round\":{round},\"id\":\"{id}\",\"hp\":{hp:.0},\"maxHp\":{mhp:.0},\"atk\":{atk:.0},\"def\":{def:.0},\"res\":{res:.0},\"side\":{side}}}\n"
    );
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = f.write_all(line.as_bytes());
    }
}

/// 解一个 `ObscuredFP`：`real = hidden ^ key`（i64），再按 **Q32.32 定点**解释。
/// 布局同 timer 的 `ObscuredLong`：`key@0x00 / hidden@0x08 / inited@0x10 / fake@0x18 / active@0x20`。
#[cfg(target_os = "windows")]
fn fp_decode(h: w::Handle, va: usize) -> Option<f64> {
    let key = w::rd_i64(h, va)?;
    let hidden = w::rd_i64(h, va + 8)?;
    let raw = ((hidden as u64) ^ (key as u64)) as i64;
    Some(raw as f64 / 4_294_967_296.0)
}

/// 一次性校准：在首只敌人身上找 `Attributes`，再在它里面找 `m_cachedData`（`ObscuredFP[]`）。
#[cfg(target_os = "windows")]
fn calibrate_attrs(h: w::Handle, enemy: usize, cal: &mut AttrCal, out: &mut String) {
    use std::fmt::Write as _;
    let _ = writeln!(out, "  ── 四维校准：首只敌人 0x{enemy:X} 的候选指针槽 ──");
    let mut found = None;
    for off in (0x88..=0xE0).step_by(8) {
        let v = w::rd_u64(h, enemy + off).unwrap_or(0);
        if v == 0 {
            continue;
        }
        // ⚠️ `v` 是**对象**，要先把它的 klass 读出来再问类名。
        // 2026-11-26 00:4x 的第一版直接把对象指针当类指针传给 `class_name`，于是所有候选都显示
        // 「类=」（空），`Attributes` 永远找不到 —— 校准白跑。
        let k = w::rd_u64(h, v as usize).unwrap_or(0);
        let cn = w::class_name(h, k).unwrap_or_default();
        if cn == "Attributes" {
            found = Some(off);
        }
        let _ = writeln!(out, "   敌人+{off:#04x} = 0x{v:X} 类={cn}");
    }
    let Some(off) = found else {
        out.push_str("   → 0x88~0xE0 里没有 `Attributes`，四维这条链这局读不到\n");
        return;
    };
    cal.enemy_off = Some(off);
    let attrs = w::rd_u64(h, enemy + off).unwrap_or(0) as usize;
    let _ = writeln!(out, "   → `Attributes` 偏移 = +{off:#04x}（0x{attrs:X}）");
    let mut fp_offsets: Vec<usize> = Vec::new();
    for aoff in (0x10..=0x100).step_by(8) {
        let v = w::rd_u64(h, attrs + aoff).unwrap_or(0);
        if v == 0 {
            continue;
        }
        let k = w::rd_u64(h, v as usize).unwrap_or(0);
        let vn = w::class_name(h, k).unwrap_or_default();
        if vn.contains("ObscuredFP") {
            fp_offsets.push(aoff);
            if fp_offsets.len() == 2 {
                break;
            }
        }
    }
    if let Some(&aoff) = fp_offsets.first() {
        cal.arr_off = Some(aoff);
        cal.cached_off = fp_offsets.get(1).copied();
        let v = w::rd_u64(h, attrs + aoff).unwrap_or(0);
        let _ = writeln!(out, "   → 第一组 `ObscuredFP[]`（m_rawData）= +{aoff:#04x}");
        let _ = writeln!(
            out,
            "   → 第二组（m_cachedData）= {}",
            cal.cached_off.map(|o| format!("+{o:#04x}")).unwrap_or_else(|| "未找到".into())
        );
        let n = w::rd_i32(h, v as usize + 0x18).unwrap_or(0);
        let _ = writeln!(out, "     长度 {n}（步长 0x28）");
        for i in 0..n.clamp(0, 12) as usize {
            let el_va = v as usize + 0x20 + i * 0x28;
            let key = w::rd_i64(h, el_va).unwrap_or(0);
            let hidden = w::rd_i64(h, el_va + 8).unwrap_or(0);
            let val = fp_decode(h, el_va).unwrap_or(f64::NAN);
            let _ = writeln!(
                out,
                "     [{i}] key=0x{key:016X} hidden=0x{hidden:016X} → {val:.1}"
            );
        }
    } else {
        out.push_str("   → `Attributes` 里没找到 `ObscuredFP` 数组（可能不是 cachedData 那条路）\n");
    }
}

/// 一拍「多类实例扫描」。先扫上次验过的区段（几十毫秒），每 5 拍回一次全量。
/// 返回这一拍验过的条数。
#[cfg(target_os = "windows")]
fn census_pass(
    h: w::Handle,
    picked: &[(&'static str, u64)],
    set: &std::collections::HashSet<u64>,
    hints: &mut Vec<(usize, usize)>,
    cal: &mut AttrCal,
    heap: &[(usize, usize)],
    pass_no: usize,
    round: Option<i32>,
    out: &mut String,
    t0: Instant,
) -> usize {
    use std::fmt::Write as _;
    let scope = if hints.is_empty() || pass_no % 5 == 0 {
        heap.to_vec()
    } else {
        hints.clone()
    };
    let hits = instances_of_classes(h, &scope, set, 200_000);
    if hits.is_empty() {
        if !hints.is_empty() {
            hints.clear();
        }
        return 0;
    }
    // 本拍 `UnitManager.enemies` 里的单位集合：**用它把「我方召唤物」挡掉**。
    // 为什么不用 `Enemy._sideTypeIndex@0x2C8`：那次读出来是一堆乱数（993640192 之类），
    // 说明 PC 上这个偏移不对，于是 side 过滤一个都没命中、样本文件一直空着（2026-11-26 03:4x）。
    let unit_mgr_cls = picked
        .iter()
        .find(|(n, _)| *n == "UnitManager")
        .map(|(_, c)| *c);
    let mut enemy_set: Option<std::collections::HashSet<usize>> = None;
    if let Some(um_cls) = unit_mgr_cls {
        if let Some((_, um)) = hits.iter().find(|(c, _)| *c == um_cls) {
            let arr = w::rd_u64(h, *um + 0x10).unwrap_or(0) as usize;
            let n = w::rd_i32(h, *um + 0x20).unwrap_or(-1);
            if arr != 0 && (0..=4096).contains(&n) {
                let mut s = std::collections::HashSet::new();
                for i in 0..n as usize {
                    if let Some(u) = w::rd_u64(h, arr + 0x20 + i * 8) {
                        if u != 0 {
                            s.insert(u as usize);
                        }
                    }
                }
                if !s.is_empty() {
                    enemy_set = Some(s);
                }
            }
        }
    }
    let mut lines: Vec<String> = Vec::new();
    let mut good_region: Option<(usize, usize)> = None;
    let mut ally = 0usize;
    for (cls, addr) in &hits {
        let name = picked
            .iter()
            .find(|(_, c)| c == cls)
            .map(|(n, _)| *n)
            .unwrap_or("?");
        let a = *addr;
        let mut ok = false;
        match name {
            "BattleController" => {
                if bc_score(h, a) >= 2 {
                    lines.push(format!("BC 0x{a:X}"));
                    dump_bc_compact(h, a, out);
                    ok = true;
                }
            }
            "Scheduler" => {
                let bc = w::rd_u64(h, a + 0x130).unwrap_or(0);
                let bn = w::rd_u64(h, bc as usize)
                    .and_then(|c| w::class_name(h, c))
                    .unwrap_or_default();
                if bn == "BattleController" {
                    let sp = w::rd_i32(h, a + 0x24).unwrap_or(-1);
                    lines.push(format!("Scheduler 0x{a:X} 已生成={sp} → BC 0x{bc:X}"));
                    ok = true;
                }
            }
            "UnitManager" => {
                let n = w::rd_i32(h, a + 0x20).unwrap_or(-1);
                if (0..=4096).contains(&n) {
                    lines.push(format!("UnitManager 0x{a:X} enemies={n}"));
                    ok = true;
                }
            }
            "BattleLogger" => {
                let bc = w::rd_u64(h, a + 0x18).unwrap_or(0);
                let bn = w::rd_u64(h, bc as usize)
                    .and_then(|c| w::class_name(h, c))
                    .unwrap_or_default();
                if bn == "BattleController" {
                    lines.push(format!("BattleLogger 0x{a:X}"));
                    ok = true;
                }
            }
            "Enemy" => {
                let id = w::rd_u64(h, a + 0x148)
                    .and_then(|p| read_str(h, p))
                    .unwrap_or_default();
                if id.starts_with("enemy_") {
                    // 阵营：**用 `UnitManager.enemies` 的成员集合判定**（`Enemy._sideTypeIndex@0x2C8`
                    // 在 PC 上读出来是乱数，不可用）。我方召唤物（例如「一个小节」）不在 enemies 里。
                    let in_enemies = enemy_set.as_ref().map_or(true, |s| s.contains(&a));
                    if !in_enemies {
                        ally += 1;
                        continue;
                    }
                    let hp = w::rd_i64(h, a + 0x40).map(fixed_to_f64).unwrap_or(f64::NAN);
                    lines.push(format!("Enemy 0x{a:X} {id} hp={hp:.0}"));
                    // 校准：只挑**活着的**敌人（`hp > 0`），最多试 3 只 —— 残留/预置体没有属性链
                    if cal.arr_off.is_none() && cal.tries < 3 && hp > 0.0 {
                        cal.tries += 1;
                        calibrate_attrs(h, a, cal, out);
                    }
                    // 校准到了就把四维一起打（`m_cachedData` 是运行时最终值）
                    if let (Some(eo), Some(ao)) = (cal.enemy_off, cal.arr_off) {
                        let attrs = w::rd_u64(h, a + eo).unwrap_or(0) as usize;
                        if attrs != 0 {
                            let arr = w::rd_u64(h, attrs + ao).unwrap_or(0) as usize;
                            if arr != 0 {
                                let v = |i: usize| {
                                    fp_decode(h, arr + 0x20 + i * 0x28).unwrap_or(f64::NAN)
                                };
                                let (mhp, atk, def, res) = (v(0), v(1), v(2), v(3));
                                lines.push(format!(
                                    "  四维 maxHp={mhp:.0} atk={atk:.0} def={def:.0} res={res:.0} spd={:.2} aspd={:.0}",
                                    v(6),
                                    v(7)
                                ));
                                // 跨局累积样本（同一个对象只记一条，**记它首次出现的回合**）
                                if hp > 0.0 && mhp > 0.0 {
                                    if let Some(r) = round {
                                        let first = *cal.first.entry(a).or_insert(r);
                                        if cal.seen.insert((first, id.clone())) {
                                            record_sample(first, &id, hp, mhp, atk, def, res, 1);
                                        }
                                    }
                                }
                            }
                        }
                    }
                    // 前 3 只把 0x38~0x68 的原始字摊开：HP / 元素盾 / 属性指针的偏移要按实机对一次
                    if lines.len() <= 3 {
                        let mut raw = String::new();
                        for off in (0x38..=0x68).step_by(8) {
                            let v = w::rd_u64(h, a + off).unwrap_or(0);
                            let f = f32::from_bits((v & 0xFFFF_FFFF) as u32);
                            raw.push_str(&format!(" {off:#04x}=0x{v:016X}(f32 {f:.1})"));
                        }
                        lines.push(format!("  原始:{raw}"));
                    }
                    ok = true;
                }
            }
            "AutoChessGameManager" => {
                let dc = w::rd_u64(h, a + 0x38).unwrap_or(0);
                let pv = w::rd_u64(h, a + 0x80).unwrap_or(0);
                let dcn = w::rd_u64(h, dc as usize)
                    .and_then(|c| w::class_name(h, c))
                    .unwrap_or_default();
                let pvn = w::rd_u64(h, pv as usize)
                    .and_then(|c| w::class_name(h, c))
                    .unwrap_or_default();
                if dcn == "AutoChessDataCenter" || pvn == "AutoChessEnemyPreviewManager" {
                    lines.push(format!("GameManager 0x{a:X} dataCenter={dcn} previewer={pvn}"));
                    ok = true;
                }
            }
            "AutoChessDataCenter" => {
                let round = w::rd_i32(h, a + 0x38).unwrap_or(-1);
                let mode = w::rd_u64(h, a + 0x50)
                    .and_then(|p| read_str(h, p))
                    .unwrap_or_default();
                if mode.starts_with("mode_") && (0..=15).contains(&round) {
                    lines.push(format!("DataCenter 0x{a:X} round={round} mode={mode}"));
                    ok = true;
                }
            }
            "AutoChessEnemyPreviewManager" => {
                let list = w::rd_u64(h, a + 0x30).unwrap_or(0);
                let n = if list == 0 {
                    -1
                } else {
                    w::rd_i32(h, list as usize + 0x18).unwrap_or(-1)
                };
                if (0..=512).contains(&n) {
                    lines.push(format!("Previewer 0x{a:X} 预览敌人 {n} 条"));
                    if n > 0 {
                        let arr = w::rd_u64(h, list as usize + 0x10).unwrap_or(0);
                        if arr != 0 {
                            for i in 0..(n as usize).min(6) {
                                let it = arr as usize + 0x20 + i * 0x20;
                                let delay = rd_f32(h, it).unwrap_or(f32::NAN);
                                let row = w::rd_i32(h, it + 4).unwrap_or(-1);
                                let col = w::rd_i32(h, it + 8).unwrap_or(-1);
                                let key = w::rd_u64(h, it + 0x10)
                                    .and_then(|p| read_str(h, p))
                                    .unwrap_or_default();
                                let cnt = w::rd_i32(h, it + 0x18).unwrap_or(-1);
                                lines.push(format!(
                                    "  预览[{i}] {key} ×{cnt} delay={delay:.1}s 格=({row},{col})"
                                ));
                            }
                        }
                    }
                    ok = true;
                }
            }
            _ => {}
        }
        if ok && good_region.is_none() {
            if let Some(r) = heap.iter().find(|(b, s2)| a >= *b && a < b + s2) {
                good_region = Some(*r);
            }
        }
    }
    if let Some(r) = good_region {
        if !hints.contains(&r) && hints.len() < 16 {
            hints.push(r);
        }
    }
    if lines.is_empty() {
        return 0;
    }
    let _ = writeln!(
        out,
        "\n[+{:>6.1}s] 验过 {} 条（候选槽 {}，扫 {} 段，友方召唤物 {}）",
        t0.elapsed().as_secs_f32(),
        lines.len(),
        hits.len(),
        scope.len(),
        ally
    );
    for l in lines.iter().take(10) {
        let _ = writeln!(out, "  {l}");
    }
    if lines.len() > 10 {
        let _ = writeln!(out, "  …… 其余 {} 条", lines.len() - 10);
    }
    lines.len()
}

// ---------------------------------------------------------------------------
// debug 专用：本回合敌人四维（内存实测，前端只在 `import.meta.env.DEV` 才开）
// ---------------------------------------------------------------------------
//
// 为什么单独一个线程、不塞进 `poll`：点读那条路一拍只有几十次 `ReadProcessMemory`（500 ms 一拍），
// 而枚举 `Enemy` 实例要按类指针扫堆（提示区段 30~80 ms、全量 1~2 s）。塞进 `poll` 会把这个节拍
// 拖长，战斗里 HUD 就卡了。debug 构建下多一个线程、战斗期约 2.5 s 一拍，可以接受。
//
// 口径全部来自 2026-11-26 的实测（研究文档 §12.8）：
//   ① 只采 `state ∈ {4,5,6}`（作战 / 联防 / BOSS战）—— 备战与结算阶段内存里只有冻结的残留对象；
//   ② 只采**本回合首次出现的指针**且 `hp > 0` —— 尸体和上一局残留一律丢掉（上一局的 BOSS 会带着
//      `hp>0` 的冻结值跨局留在同一地址上，光看 `hp>0` 会把它算进来）；
//   ③ 线程起来时先把当时能看到的指针全登记成「旧的」（基线），之后新出现的才算这一回合的。
//      所以**线程是在某场战斗中间才起来的话，那一回合不给数**，从下一个回合才有 —— 这是有意的：
//      宁可少一格，也不拿旧值冒充本回合。

static ENEMY_STATS_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static ENEMY_STATS_EPOCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// 开（幂等）。**只在 debug 构建启用**（ADR-0243；`lib.rs` setup 里带 cfg 调）：
/// 采样结果写 `enemy-stats/*.jsonl` 供对表；读数**不上屏**（ADR-0101）。
pub fn enemy_stats_start(app: tauri::AppHandle) {
    if !cfg!(debug_assertions) {
        let _ = app;
        return;
    }
    if ENEMY_STATS_ON.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    crate::log_line(&app, "四维采样：线程启动（自动写 enemy-stats）");
    let epoch = ENEMY_STATS_EPOCH.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    std::thread::spawn(move || {
        let _ = enemy_stats_worker(app, epoch);
    });
}

/// 关，并把已采到的值清掉（HUD 关掉 / 退出 debug 面板时调）。
pub fn enemy_stats_stop() {
    if !cfg!(debug_assertions) {
        return;
    }
    ENEMY_STATS_ON.store(false, std::sync::atomic::Ordering::SeqCst);
    ENEMY_STATS_EPOCH.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    with_state(|s| {
        s.enemy_stats.clear();
        s.enemy_stats_round = None;
        s.enemy_stats_at = 0;
    });
}

/// 一条「敌人对象 × 一拍」的原始读数。
#[cfg(target_os = "windows")]
#[derive(Clone, Debug)]
struct EnemySample {
    ptr: usize,
    id: String,
    hp: f64,
    max_hp: f64,
    atk: f64,
    def: f64,
    res: f64,
    move_speed: f64,
    attack_speed: f64,
}

/// 找 `Enemy` 那个 il2cpp 类的指针（`Torappu.Enemy`）。
///
/// 与探针 `probe_auto` 同一套：一趟名字串扫描 + 一趟槽扫描（这台机器约 12~19 s），
/// 所以**每个进程只跑一次**，结果由调用方缓存。
#[cfg(target_os = "windows")]
fn enemy_class_of(h: w::Handle) -> u64 {
    let mut all = w::regions_module(h);
    all.extend_from_slice(&w::regions(h));
    let raw = ascii_hits_multi(h, &all, &["Enemy"]);
    let cands = classes_from_name_hits(h, &all, &raw);
    let mut fallback = 0u64;
    for (n, c) in cands.iter() {
        if *n != "Enemy" {
            continue;
        }
        if fallback == 0 {
            fallback = *c;
        }
        // 名字要对得上（`ascii_hits_multi` 是子串命中，`AutoChessEnemyPreviewManager` 之类也会进来）
        if w::class_name(h, *c).as_deref() != Some("Enemy") {
            continue;
        }
        let ns = w::rd_u64(h, *c as usize + 0x18)
            .and_then(|p| read_cstr(h, p, 128))
            .unwrap_or_default();
        if ns.starts_with("Torappu") {
            return *c;
        }
    }
    fallback
}

/// 一拍「敌人实例 + 四维」扫描（只读；不打印）。
///
/// `hints` = 上次命中过的区段：先扫它（几十毫秒），每 5 拍回一次全量 —— 和 `census_pass` 同一个套路。
/// `cal` 负责运行时校准 `Attributes` / `m_cachedData` 两个偏移（写死会随客户端版本漂）。
#[cfg(target_os = "windows")]
fn enemy_stat_pass(
    h: w::Handle,
    cls: u64,
    heap: &[(usize, usize)],
    hints: &mut Vec<(usize, usize)>,
    cal: &mut AttrCal,
    pass_no: usize,
) -> (Vec<EnemySample>, usize) {
    let scope = if hints.is_empty() || pass_no % 5 == 0 {
        heap.to_vec()
    } else {
        hints.clone()
    };
    let mut set = std::collections::HashSet::new();
    set.insert(cls);
    let hits = instances_of_classes(h, &scope, &set, 200_000);
    let mut out: Vec<EnemySample> = Vec::new();
    let mut good_region: Option<(usize, usize)> = None;
    for (_cls, addr) in &hits {
        let a = *addr;
        let id = w::rd_u64(h, a + 0x148)
            .and_then(|p| read_str(h, p))
            .unwrap_or_default();
        if !id.starts_with("enemy_") {
            continue;
        }
        let hp = w::rd_i64(h, a + 0x40)
            .map(fixed_to_f64)
            .unwrap_or(f64::NAN);
        // 校准只挑**活着的**敌人（残留 / 预置体没有属性链），最多试 3 只
        if cal.arr_off.is_none() && cal.tries < 3 && hp > 0.0 {
            cal.tries += 1;
            let mut junk = String::new();
            calibrate_attrs(h, a, cal, &mut junk);
        }
        let (Some(eo), Some(ao)) = (cal.enemy_off, cal.arr_off) else {
            continue;
        };
        let attrs = w::rd_u64(h, a + eo).unwrap_or(0) as usize;
        if attrs == 0 {
            continue;
        }
        let arr = w::rd_u64(h, attrs + ao).unwrap_or(0) as usize;
        if arr == 0 {
            continue;
        }
        let v = |i: usize| fp_decode(h, arr + 0x20 + i * 0x28).unwrap_or(f64::NAN);
        let cached_move_speed = cal
            .cached_off
            .and_then(|co| w::rd_u64(h, attrs + co))
            .and_then(|a| fp_decode(h, a as usize + 0x20 + 6 * 0x28))
            .unwrap_or(f64::NAN);
        let (max_hp, atk, def, res, attack_speed) = (v(0), v(1), v(2), v(3), v(7));
        let move_speed = if cached_move_speed > 0.0 { cached_move_speed } else { v(6) };
        if !(max_hp > 0.0) {
            continue;
        }
        if good_region.is_none() {
            if let Some(r) = heap.iter().find(|(b, s2)| a >= *b && a < b + s2) {
                good_region = Some(*r);
            }
        }
        out.push(EnemySample {
            ptr: a,
            id,
            hp,
            max_hp,
            atk,
            def,
            res,
            move_speed,
            attack_speed,
        });
    }
    // 提示区段扫空了 = 对象换地方了：清掉提示，下一拍回全量
    if hits.is_empty() && !hints.is_empty() {
        hints.clear();
    }
    if let Some(r) = good_region {
        if !hints.contains(&r) && hints.len() < 16 {
            hints.push(r);
        }
    }
    // 第二个返回值是**类指针命中数**（还没过 `enemy_` / 存活 / 四维这些筛子）。心跳把它和最终样本数
    // 一起打出来，才能一眼分清「一个 Enemy 实例都没扫到」和「扫到了但四维读不出来」。
    (out, hits.len())
}

/// 自动落盘：本拍新出现的（回合, 敌人）→ `%APPDATA%\...\enemy-stats\match-<seed>.jsonl`。
///
/// 为什么写盘而不是只广播：发行版不上屏括号，但对表（`scripts/verify_enemy_scale.mjs`）要有原始数据。
/// 文件按 `stageSeed` 分，跨局不混；`written` 是「这一局写过的 (回合, id) → (maxHp, atk, n)」，
/// 值没变就不重复写（一拍 2.5 s，一局下来也只有几百行）。
#[cfg(target_os = "windows")]
fn append_enemy_stats(
    seed: i32,
    mode_id: &str,
    round: i32,
    phase: i32,
    list: &[LiveEnemyStat],
    written: &mut std::collections::HashMap<(i32, String), (f64, f64, f64, f64, u32)>,
) {
    let Some(paths) = crate::instance::paths() else {
        return;
    };
    let dir = paths.dir.join("enemy-stats");
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let name = if seed != 0 {
        format!("match-{seed}.jsonl")
    } else {
        "match-unknown.jsonl".to_string()
    };
    let path = dir.join(name);
    let mut buf = String::new();
    for s in list {
        let key = (round, s.enemy_id.clone());
        let sig = (s.max_hp, s.atk, s.move_speed, s.attack_speed, s.n);
        if written.get(&key) == Some(&sig) {
            continue;
        }
        written.insert(key, sig);
        let line = serde_json::json!({
            "t": now_ms() / 1000,
            "seed": seed,
            "modeId": mode_id,
            "round": round,
            "phase": phase,
            "enemyId": s.enemy_id,
            "ptr": format!("0x{:X}", s.ptr),
            "maxHp": s.max_hp,
            "atk": s.atk,
            "def": s.def,
            "res": s.res,
            "moveSpeed": s.move_speed,
            "attackSpeed": s.attack_speed,
            "hp": s.hp,
            "n": s.n,
        });
        buf.push_str(&line.to_string());
        buf.push('\n');
    }
    if buf.is_empty() {
        return;
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        use std::io::Write as _;
        let _ = f.write_all(buf.as_bytes());
    }
}

/// 对象的类指针（`Il2CppObject.klass@0x0`）。
#[cfg(target_os = "windows")]
fn class_of(h: w::Handle, obj: usize) -> u64 {
    w::rd_u64(h, obj).unwrap_or(0)
}

/// `Scheduler.m_managedWaveEnemies@0xC0` 是不是真的 `List<Enemy>`：前几只的类指针要等于 `Enemy`
/// 的 `Il2CppClass`，且 `+0x148` 读出来是 `enemy_*`。
#[cfg(target_os = "windows")]
fn looks_like_enemy_list(h: w::Handle, list: usize, enemy_cls: u64) -> bool {
    if list == 0 {
        return false;
    }
    let items = list_items(h, list as u64, 8);
    if items.is_empty() {
        return false;
    }
    items.iter().take(3).all(|it| {
        let a = *it as usize;
        class_of(h, a) == enemy_cls
            && w::rd_u64(h, a + 0x148)
                .and_then(|p| read_str(h, p))
                .map(|s| s.starts_with("enemy_"))
                .unwrap_or(false)
    })
}

/// 从服务端状态对象取 `Scheduler`（**廉价路径**，优先用它）：
/// `AutoChessBattleStatusDataModel.m_selfBattleStatusInfo@0x20`（`Dictionary<int, SelfBattleRoundStatus>`）
/// → 任一值 `SelfBattleRoundStatus.m_scheduler@0x38` → `Scheduler.m_managedWaveEnemies@0xC0`。
///
/// 状态对象是生产链路本来就在读的那个，所以这条路不用找类、不用扫堆。
#[cfg(target_os = "windows")]
fn scheduler_from_status(h: w::Handle, status: usize, enemy_cls: u64) -> Option<usize> {
    let dict = w::rd_u64(h, status + 0x20).unwrap_or(0) as usize;
    if dict == 0 {
        return None;
    }
    let entries = w::rd_u64(h, dict + 0x18).unwrap_or(0) as usize;
    let count = w::rd_i32(h, dict + 0x20).unwrap_or(0).clamp(0, 64) as usize;
    if entries == 0 || count == 0 {
        return None;
    }
    for i in 0..count {
        // 字典 Entry 的步长按 0x18（int key + 8 字节 value）与 0x10 两种都试一遍，
        // 命中判据是「值对象的类名确实是 SelfBattleRoundStatus」+ 它的 0x38 能读出敌人列表。
        for stride in [0x18usize, 0x10] {
            let v = w::rd_u64(h, entries + 0x20 + i * stride + 0x10).unwrap_or(0) as usize;
            if v == 0 {
                continue;
            }
            if w::class_name(h, class_of(h, v)).as_deref() != Some("SelfBattleRoundStatus") {
                continue;
            }
            let s = w::rd_u64(h, v + 0x38).unwrap_or(0) as usize;
            if s == 0 {
                continue;
            }
            let list = w::rd_u64(h, s + 0xC0).unwrap_or(0) as usize;
            if looks_like_enemy_list(h, list, enemy_cls) {
                return Some(s);
            }
        }
    }
    None
}

/// 从 `AutoChessDataCenter` 取 `Scheduler`（**首选**）：
/// `DataCenter.battleStatus@0xF0` → `AutoChessBattleStatusDataModel.m_selfBattleStatusInfo@0x20`
/// （`Dictionary<int, SelfBattleRoundStatus>`）→ 任一值 `SelfBattleRoundStatus.m_scheduler@0x38`
/// → `Scheduler.m_managedWaveEnemies@0xC0`。
///
/// 注意别拿服务端那份 `AutoChessBattleSceneStatus` 来走：它 `+0x18` 是 `round`、`+0x20` 是
/// `forceEndTs`，根本没有 Scheduler（2026-12-03 实机诊断就是这个结果）。
#[cfg(target_os = "windows")]
fn scheduler_from_center(h: w::Handle, center: usize, enemy_cls: u64) -> Option<usize> {
    let bs = w::rd_u64(h, center + 0xF0).unwrap_or(0) as usize;
    if bs == 0 {
        return None;
    }
    let dict = w::rd_u64(h, bs + 0x20).unwrap_or(0) as usize;
    if dict == 0 {
        return None;
    }
    let entries = w::rd_u64(h, dict + 0x18).unwrap_or(0) as usize;
    let count = w::rd_i32(h, dict + 0x20).unwrap_or(0).clamp(0, 64) as usize;
    if entries == 0 || count == 0 {
        return None;
    }
    for i in 0..count {
        for stride in [0x18usize, 0x10] {
            let v = w::rd_u64(h, entries + 0x20 + i * stride + 0x10).unwrap_or(0) as usize;
            if v == 0 {
                continue;
            }
            if w::class_name(h, class_of(h, v)).as_deref() != Some("SelfBattleRoundStatus") {
                continue;
            }
            let s = w::rd_u64(h, v + 0x38).unwrap_or(0) as usize;
            if s == 0 {
                continue;
            }
            let list = w::rd_u64(h, s + 0xC0).unwrap_or(0) as usize;
            if looks_like_enemy_list(h, list, enemy_cls) {
                return Some(s);
            }
        }
    }
    None
}

/// **一次性诊断**：把「状态对象 → Scheduler」沿途每个候选都打出来（只在链连续失败时写一行）。
///
/// 要回答的是：`m_selfBattleStatusInfo@0x20`（字典）在战斗中到底有没有值、字典 Entry 的步长是
/// 0x18 还是 0x10、以及 `helpBattleStatus@0x38` / `m_roundStatus@0x18` 这两条旁路能不能直接拿到 Scheduler。
#[cfg(target_os = "windows")]
fn diagnose_center_chain(h: w::Handle, center: usize, enemy_cls: u64) -> String {
    use std::fmt::Write as _;
    let mut o = String::new();
    let bs = w::rd_u64(h, center + 0xF0).unwrap_or(0) as usize;
    let rd = |off: usize| w::rd_u64(h, bs + off).unwrap_or(0) as usize;
    let (dict, help, round_status) = (rd(0x20), rd(0x38), rd(0x18));
    let cname = |p: usize| {
        if p == 0 {
            String::new()
        } else {
            w::class_name(h, class_of(h, p)).unwrap_or_default()
        }
    };
    let _ = write!(
        o,
        "链诊断 center=0x{center:X} battleStatus=0x{bs:X} +0x18={}(0x{round_status:X}) +0x38={}(0x{help:X})",
        cname(round_status),
        cname(help)
    );
    // 旁路一：+0x18 本身就是 SelfBattleRoundStatus
    if cname(round_status) == "SelfBattleRoundStatus" {
        let s = w::rd_u64(h, round_status + 0x38).unwrap_or(0) as usize;
        let list = w::rd_u64(h, s + 0xC0).unwrap_or(0) as usize;
        let _ = write!(o, " · 旁路A sched=0x{s:X} 列表ok={}", looks_like_enemy_list(h, list, enemy_cls));
    }
    // 旁路二：+0x38 helpBattleStatus → +0x28 scheduler
    if help != 0 {
        let s = w::rd_u64(h, help + 0x28).unwrap_or(0) as usize;
        let list = w::rd_u64(h, s + 0xC0).unwrap_or(0) as usize;
        let _ = write!(o, " · 旁路B sched=0x{s:X} 列表ok={}", looks_like_enemy_list(h, list, enemy_cls));
    }
    // 主路：字典
    if dict == 0 {
        o.push_str(" · 字典=0");
        return o;
    }
    let entries = w::rd_u64(h, dict + 0x18).unwrap_or(0) as usize;
    let count = w::rd_i32(h, dict + 0x20).unwrap_or(-1);
    let _ = write!(o, " · 字典=0x{dict:X} entries=0x{entries:X} count={count}");
    for i in 0..count.clamp(0, 3) as usize {
        for stride in [0x18usize, 0x10] {
            let v = w::rd_u64(h, entries + 0x20 + i * stride + 0x10).unwrap_or(0) as usize;
            let _ = write!(o, " · e{i}/s{stride:X}=0x{v:X}({})", cname(v));
        }
    }
    o
}

/// 找本局的 `Torappu.Battle.Scheduler` 实例（**兜底**：状态对象那条路走不通时才用，代价是一次类名扫）。
///
/// 为什么是它：`Scheduler.m_managedWaveEnemies@0xC0` 就是 `List<Enemy>`（本波次场上的敌人），
/// 拿它比扫堆便宜几个数量级。类名串在私有堆里也有（镜像里没有，2026-11-25 实测），
/// 所以这里和 `enemy_class_of` 一样把镜像 + 堆一起扫。
#[cfg(target_os = "windows")]
fn find_scheduler(h: w::Handle, heap: &[(usize, usize)], enemy_cls: u64) -> Option<usize> {
    let mut all = w::regions_module(h);
    all.extend_from_slice(heap);
    let mut cands = class_from_name_near(h, &all, "Scheduler");
    cands.sort_unstable();
    for cls in cands {
        if w::class_name(h, cls).as_deref() != Some("Scheduler") {
            continue;
        }
        for inst in instances_of_class(h, heap, cls, 200) {
            let list = w::rd_u64(h, inst + 0xC0).unwrap_or(0) as usize;
            if looks_like_enemy_list(h, list, enemy_cls) {
                return Some(inst);
            }
        }
    }
    None
}

/// 点读 `Scheduler.m_managedWaveEnemies`，把每个 `Enemy` 的四维读出来（不扫堆）。
///
/// 属性链与 `enemy_stat_pass` 完全同一套（`calibrate_attrs` 校准 `m_attributes` / `m_rawData`），
/// 区别只在**枚举方式**：这里顺着列表走，不是按类指针扫全堆。
#[cfg(target_os = "windows")]
fn scheduler_enemies(
    h: w::Handle,
    sched: usize,
    enemy_cls: u64,
    cal: &mut AttrCal,
) -> Vec<EnemySample> {
    let list = w::rd_u64(h, sched + 0xC0).unwrap_or(0) as usize;
    if list == 0 {
        return Vec::new();
    }
    let mut out: Vec<EnemySample> = Vec::new();
    for it in list_items(h, list as u64, 512) {
        let a = it as usize;
        if class_of(h, a) != enemy_cls {
            continue;
        }
        let Some(id) = w::rd_u64(h, a + 0x148).and_then(|p| read_str(h, p)) else {
            continue;
        };
        if !id.starts_with("enemy_") {
            continue;
        }
        let hp = w::rd_i64(h, a + 0x40)
            .map(fixed_to_f64)
            .unwrap_or(f64::NAN);
        if cal.arr_off.is_none() && cal.tries < 3 && hp > 0.0 {
            cal.tries += 1;
            let mut junk = String::new();
            calibrate_attrs(h, a, cal, &mut junk);
        }
        let (Some(eo), Some(ao)) = (cal.enemy_off, cal.arr_off) else {
            continue;
        };
        let attrs = w::rd_u64(h, a + eo).unwrap_or(0) as usize;
        if attrs == 0 {
            continue;
        }
        let arr = w::rd_u64(h, attrs + ao).unwrap_or(0) as usize;
        if arr == 0 {
            continue;
        }
        let v = |i: usize| fp_decode(h, arr + 0x20 + i * 0x28).unwrap_or(f64::NAN);
        let cached_move_speed = cal
            .cached_off
            .and_then(|co| w::rd_u64(h, attrs + co))
            .and_then(|a| fp_decode(h, a as usize + 0x20 + 6 * 0x28))
            .unwrap_or(f64::NAN);
        let (max_hp, atk, def, res, attack_speed) = (v(0), v(1), v(2), v(3), v(7));
        let move_speed = if cached_move_speed > 0.0 { cached_move_speed } else { v(6) };
        if !(max_hp > 0.0) {
            continue;
        }
        out.push(EnemySample {
            ptr: a,
            id,
            hp,
            max_hp,
            atk,
            def,
            res,
            move_speed,
            attack_speed,
        });
    }
    out
}

/// 采样线程的心跳间隔（秒）。见 `enemy_stats_worker` 里的心跳那一段。
#[cfg(target_os = "windows")]
const BEAT_SECS: u64 = 15;
/// 没在扫的那段时间（没进对局 / 对局结算了）心跳放慢到 2 分钟一行 —— 只是为了能证明
/// 「线程还在、不是在某个 `continue` 里饿死了」，没必要 15 s 刷一条。
#[cfg(target_os = "windows")]
const BEAT_IDLE_SECS: u64 = 120;

/// 采样线程：战斗阶段里每约 2.5 s 一拍，把「本回合新出现的活体敌人」按 id 聚合成四维。
#[cfg(target_os = "windows")]
fn enemy_stats_worker(app: tauri::AppHandle, epoch: u64) -> Result<(), String> {
    use std::collections::HashMap;
    use std::sync::atomic::Ordering as AO;

    let mut last_pid: u32 = 0;
    let mut cls: u64 = 0;
    let mut cal = AttrCal::default();
    let mut hints: Vec<(usize, usize)> = Vec::new();
    let mut heap: Vec<(usize, usize)> = Vec::new();
    let mut heap_at = Instant::now()
        .checked_sub(std::time::Duration::from_secs(60))
        .unwrap_or_else(Instant::now);
    // 指针 → 首次见到的回合（`-1` = 线程起来时就在的旧对象）
    let mut first: HashMap<usize, i32> = HashMap::new();
    let mut baseline_done = false;
    let mut pass_no = 0usize;
    // `Scheduler` 实例地址：**每局找一次**，之后 `m_managedWaveEnemies` 只点读（ADR-0070）。
    // 0 = 还没找到 / 这局找不到 → 退回扫堆那条老路。
    let mut sched: usize = 0;
    let mut last_payload: Vec<LiveEnemyStat> = Vec::new();
    let mut last_round_seen: i32 = 0;
    let mut last_seed: i32 = 0;
    // 这一局已经写进 `enemy-stats/*.jsonl` 的 (回合, id) → (maxHp, atk, n)；换局清空
    let mut written: HashMap<(i32, String), (f64, f64, f64, f64, u32)> = HashMap::new();
    // 心跳：每 [`BEAT_SECS`] 秒一行，回答「线程还活着吗 / 现在卡在哪一步」
    let mut last_beat = Instant::now();
    let mut beat_passes: u64 = 0;
    let mut beat_hits: usize = 0;
    let mut beat_samples: usize = 0;
    let mut beat_max_ms: u64 = 0;
    // 这一窗里有几拍是走**指针链**读到的（ADR-0070）：心跳里的 `链=` 就靠它判断链是否真的生效
    let mut beat_chain: u64 = 0;
    // 类名扫那条兜底路很贵（一次 3~4 s），每局最多试 3 次、间隔 60 s
    let mut sched_tries: u8 = 0;
    let mut sched_last = Instant::now()
        .checked_sub(std::time::Duration::from_secs(60))
        .unwrap_or_else(Instant::now);

    loop {
        if !ENEMY_STATS_ON.load(AO::SeqCst) || ENEMY_STATS_EPOCH.load(AO::SeqCst) != epoch {
            return Ok(());
        }
        let snap = snapshot_now();
        let state = snap.status.as_ref().map(|s| s.state).unwrap_or(-1);
        let round = snap.status.as_ref().map(|s| s.round).unwrap_or(0);
        // ① 换局检测：回合倒着走（15 → 1）= 上一局结束了，所有指针作废、重新建基线
        if round > 0 {
            if last_round_seen > 0 && round < last_round_seen {
                first.clear();
                baseline_done = false;
                hints.clear();
                last_payload.clear();
                written.clear();
                sched = 0; // 换局 = 换一个 Scheduler 实例
                sched_tries = 0; // 新一局重新给兜底路 3 次机会（诊断也只写一次）
            }
            last_round_seen = round;
            // ①b **不要按回合重画基线**（2026-12-02 晚改回来）。
            //
            // 回合表是「按**生成**回合查」的：一只怪保留它出生那一回合的累计倍率，之后跨回合都不变
            // （`docs/research/第三方项目_ArkFramework与Arknights_timer_可用性.md` §12.5 / §12.7，
            // ADR-0041 §9 尾部那句）。所以「本回合新刷出来的」= **指针第一次出现的回合**，
            // `first` 必须跨回合保留；每回合清空会把上一回合遗留的活单位重新贴上本回合的标签，
            // 采出来就是「同一只 id 从 R1 到 R15 数值完全一样、n 从 7 涨到 29」（2026-12-02 实测）。
            // 地址复用不是问题：GC 复用地址时，对象会在自己出生的那一回合被记为新的 —— 那正是要的。
        }
        // ② 什么时候才该扫堆：
        //    · 还在建基线（`!baseline_done`）—— 备战阶段也扫，因为**备战阶段内存里只有旧对象**，
        //      这时候建基线最干净：把上一波的残留全登记成「旧的」，进战斗后新刷的才是「新的」。
        //      不这么做的话（只在战斗里建基线），基线那一拍会把**本回合刚刷出来的怪**也标成旧的，
        //      那一整回合就没有数了（2026-11-26 自查发现的）。
        //    · 正在战斗中（`state ∈ {4,5,6}`）且主扫描在跑。
        //
        // 带上 `snap.running`：主扫描一停（用户收起 HUD / 点「扫描中」），`status` 里还是停之前那一拍
        // 的值，光看 `state` 会以为还在战斗里、白白继续扫堆。
        let battle = snap.running && matches!(state, 4 | 5 | 6) && round > 0;
        // 心跳：每 15 s 一行（一场也就几十行，相对 2.5 s 一拍的扫描可以忽略）。有了它，
        // 「括号 / jsonl 没出来」时先看这行还跳不跳：跳 → 线程活着，看 running/battle/baseline
        // 卡在哪个条件；`命中=0` → 一个 Enemy 实例都没扫到（类指针或区段表的问题）；
        // `命中>0 样本=0` → 扫到了但 `enemy_` / 四维读不出来。不跳 → 线程死了（看 app.log 尾巴）。
        if last_beat.elapsed()
            >= std::time::Duration::from_secs(if snap.running { BEAT_SECS } else { BEAT_IDLE_SECS })
        {
            last_beat = Instant::now();
            crate::log_line(
                &app,
                &format!(
                    "四维采样：心跳 state={state} round={round} running={} battle={battle} \
                     baseline={baseline_done} pass={pass_no} 扫={beat_passes} \
                     命中={beat_hits} 样本={beat_samples} 链={beat_chain} 最长={beat_max_ms}ms 状态=0x{} 区段={} 提示={} 已写={}",
                    snap.running,
                    snap.status_addr,
                    heap.len(),
                    hints.len(),
                    written.len()
                ),
            );
            beat_passes = 0;
            beat_hits = 0;
            beat_samples = 0;
            beat_chain = 0;
            beat_max_ms = 0;
        }
        if !snap.running || (!battle && baseline_done) {
            if !snap.enemy_stats.is_empty() || snap.enemy_stats_round.is_some() {
                with_state(|s| {
                    s.enemy_stats.clear();
                    s.enemy_stats_round = None;
                    s.enemy_stats_at = 0;
                });
                last_payload.clear();
                publish(&app);
            }
            std::thread::sleep(std::time::Duration::from_millis(400));
            continue;
        }
        // ③ 拿进程；换进程（游戏重启）就把所有缓存作废
        let Some(pid) = w::find_pid(GAME_EXE) else {
            std::thread::sleep(std::time::Duration::from_millis(1_000));
            continue;
        };
        let Some(proc) = w::open(pid) else {
            std::thread::sleep(std::time::Duration::from_millis(1_000));
            continue;
        };
        if pid != last_pid {
            last_pid = pid;
            cls = 0;
            sched = 0;
            cal = AttrCal::default();
            hints.clear();
            first.clear();
            baseline_done = false;
            written.clear();
            heap.clear();
            heap_at = Instant::now()
                .checked_sub(std::time::Duration::from_secs(60))
                .unwrap_or_else(Instant::now);
        }
        if cls == 0 {
            cls = enemy_class_of(proc.handle);
            if cls == 0 {
                std::thread::sleep(std::time::Duration::from_millis(1_500));
                continue;
            }
            // 只有 `app.log` 一条痕：这一行不在的话，「卡片上没有括号」就说明线程压根没走到这一步
            crate::log_line(&app, &format!("四维采样：Enemy 类 0x{cls:X}"));
        }
        // 区段表 3 s 刷一次就够（`VirtualQueryEx` 要把整个地址空间走一遍）
        if heap_at.elapsed() >= std::time::Duration::from_secs(3) {
            heap = w::regions(proc.handle);
            heap_at = Instant::now();
        }
        // ① 先试指针链：`Scheduler.m_managedWaveEnemies@0xC0` 就是本波次场上的 `List<Enemy>`
        //    （ADR-0070）。找到就全程点读，**一个字节的堆扫描都不做**；找不到才退回扫堆那条老路。
        let t_pass = Instant::now();
        let mut samples: Vec<EnemySample> = Vec::new();
        // 缓存的 `sched` 每拍核一次类名（一次点读）：换局后地址被回收给别的对象时，一读就能发现
        if sched != 0 && w::class_name(proc.handle, class_of(proc.handle, sched)).as_deref() != Some("Scheduler") {
            sched = 0;
        }
        if sched == 0 && battle {
            let center = snap.center_addr;
            if center != 0 {
                sched = scheduler_from_center(proc.handle, center, cls).unwrap_or(0);
            }
            if sched == 0 && sched_tries < 3 && sched_last.elapsed().as_secs() >= 60 {
                sched_tries += 1;
                sched_last = Instant::now();
                sched = find_scheduler(proc.handle, &heap, cls).unwrap_or(0);
                if sched == 0 {
                    crate::log_line(&app, "四维采样：链没找到（DataCenter 那条路 + 类名扫都失败）");
                    if sched_tries == 1 && center != 0 {
                        crate::log_line(&app, &diagnose_center_chain(proc.handle, center, cls));
                    }
                }
            }
            if sched != 0 {
                crate::log_line(&app, &format!("四维采样：链 Scheduler=0x{sched:X}"));
            }
        }
        if sched != 0 {
            samples = scheduler_enemies(proc.handle, sched, cls, &mut cal);
            beat_chain += 1;
        }
        let mut hits = samples.len();
        let mut was_full = false;
        if samples.is_empty() && sched == 0 {
            // 这一拍是不是**全量**扫（提示区段扫是常态、也容易漏 —— 见「空结果不许上屏」）
            was_full = hints.is_empty() || pass_no % 5 == 0;
            let (s, h) = enemy_stat_pass(proc.handle, cls, &heap, &mut hints, &mut cal, pass_no);
            samples = s;
            hits = h;
        }
        let pass_ms = t_pass.elapsed().as_millis() as u64;
        pass_no += 1;
        beat_passes += 1;
        beat_hits += hits;
        beat_samples += samples.len();
        beat_max_ms = beat_max_ms.max(pass_ms);

        // ④ 建基线：线程起来那一拍能看到的全算旧的（-1），一个都不采集
        if !baseline_done {
            // 走链时列表里就是**场上这一波**，没有扫堆那种「上一局/上一回合的冻结对象」，
            // 所以在战斗中第一次读到就直接记成本回合的，不必白扔一拍等基线（ADR-0070）。
            let tag = if sched != 0 && battle { round } else { -1 };
            for s in &samples {
                first.entry(s.ptr).or_insert(tag);
            }
            baseline_done = true;
            if tag < 0 {
                std::thread::sleep(std::time::Duration::from_millis(300));
                continue;
            }
        }
        // 之后新出现的指针 = 当前这一回合刷出来的
        for s in &samples {
            first.entry(s.ptr).or_insert(round);
        }
        // 基线拍落在备战阶段：还没进战斗，不聚合，等进战斗再采
        if !battle {
            std::thread::sleep(std::time::Duration::from_millis(400));
            continue;
        }

        // ⑤ 聚合：只要「首次出现在本回合」且 hp>0 的。
        //
        // 口径来自 actool 的取证（`docs/research/第三方项目_ArkFramework与Arknights_timer_可用性.md`
        // §12.8）：敌人只在**出生那一回合**被模拟，回合结束后对象留在内存里、hp 冻结；
        // 上一局的残留对象在下一局 R1 之前就存在（首见回合早于本局 R1，被基线挡成 `-1`）；
        // 还有一批「未缩放的预览对象」从不 `hp>0` —— 所以 `hp>0` 这一条必须留，但**不能**拿它当
        // 「在场」判据，真正的判据是「指针首次出现的回合」（`first`，跨回合保留）。
        let mut agg: std::collections::BTreeMap<String, LiveEnemyStat> = std::collections::BTreeMap::new();
        for s in &samples {
            if first.get(&s.ptr).copied() != Some(round) {
                continue;
            }
            if !(s.hp > 0.0) {
                continue;
            }
            let e = agg.entry(s.id.clone()).or_insert_with(|| LiveEnemyStat {
                enemy_id: s.id.clone(),
                max_hp: s.max_hp,
                atk: s.atk,
                def: s.def,
                res: s.res,
                move_speed: s.move_speed,
                attack_speed: s.attack_speed,
                hp: s.hp,
                n: 0,
                ptr: s.ptr as u64,
            });
            // 同 id 多只取 maxHp 最大的那只（同一回合同 id 数值相同，取谁都一样；取最大最不容易踩到半初始化）
            if s.max_hp > e.max_hp {
                e.max_hp = s.max_hp;
                e.atk = s.atk;
                e.def = s.def;
                e.res = s.res;
                e.move_speed = s.move_speed;
                e.attack_speed = s.attack_speed;
                e.hp = s.hp;
                e.ptr = s.ptr as u64;
            }
            e.n += 1;
        }
        let list: Vec<LiveEnemyStat> = agg.into_values().collect();
        // **提示区段那一拍扫空 = 不算数**：对象可能刚好不在提示的区段里（`enemy_stat_pass` 扫空会清
        // 提示，下一拍就回全量）。不挡的话卡片上的括号会 2.5 s 一亮一灭 ——
        // 2026-11-26 实机 app.log 就是一串「R12 采到 3 种 / R12 采到 0 种」交替。
        if !was_full && list.is_empty() {
            std::thread::sleep(std::time::Duration::from_millis(2_500));
            continue;
        }
        let changed = list.len() != last_payload.len()
            || list
                .iter()
                .zip(last_payload.iter())
                .any(|(a, b)| {
                    a.enemy_id != b.enemy_id
                        || a.max_hp != b.max_hp
                        || a.atk != b.atk
                        || a.move_speed != b.move_speed
                        || a.attack_speed != b.attack_speed
                        || a.n != b.n
                });
        if changed {
            last_payload = list.clone();
            let at = now_ms();
            let (n, round_now) = (list.len(), round);
            // 自动落盘（仅 debug 构建）：按 seed 分文件，供 `verify_enemy_scale.mjs` 对表
            let (seed, mode_id) = snap
                .scene
                .as_ref()
                .map(|s| (s.stage_seed, s.mode_id.clone().unwrap_or_default()))
                .unwrap_or((0, String::new()));
            // 换 seed（新一局 / 重连）也算换局：上一局的 `written` 不能挡这一局同 (回合, id) 的第一次写
            if seed != 0 && seed != last_seed {
                written.clear();
                last_seed = seed;
                // 新 seed = 新一局：`Scheduler` 重找（地址可能被复用给别的对象）
                sched = 0;
            }
            append_enemy_stats(seed, &mode_id, round, state, &list, &mut written);
            with_state(|s| {
                s.enemy_stats = list;
                s.enemy_stats_round = Some(round as u32);
                s.enemy_stats_at = at;
            });
            // 每变一次留一行（一场最多十几次），排查「括号怎么还没出来」时直接看 app.log
            crate::log_line(&app, &format!("四维采样：R{round_now} 采到 {n} 种"));
            publish(&app);
        }
        std::thread::sleep(std::time::Duration::from_millis(2_500));
    }
}

#[cfg(not(target_os = "windows"))]
fn enemy_stats_worker(_app: tauri::AppHandle, _epoch: u64) -> Result<(), String> {
    Ok(())
}

/// **自动模式**：自己读「回合 / 阶段」，自己决定何时采样 —— 不用人喊。
///
/// - `sd`（`AutoChessBattleSceneData`）走生产同一条路（`scan_scope` → `find_battle_scene`），找到就钉住；
/// - 准备阶段只做十几次点读（`read_chain`），几乎不占 CPU；
/// - `state ∈ {4,5,6,104}`（战斗/联防）立刻切到「多类实例扫描」；阶段读不出时退化成每 5 拍盲扫一次；
/// - 战斗结束后再跟 3 秒（收尾那几帧也有信息），然后回到点读。
#[cfg(target_os = "windows")]
pub fn probe_auto(secs: u64) -> String {
    use std::collections::HashSet;
    use std::fmt::Write as _;
    let mut out = String::new();
    let Some(pid) = w::find_pid(GAME_EXE) else {
        return "没找到 Arknights.exe\n".into();
    };
    let Some(proc) = w::open(pid) else {
        return "打不开进程（要提权）\n".into();
    };
    let h = proc.handle;
    let t0 = Instant::now();
    let _ = writeln!(
        out,
        "elevated={} pid={pid} 自动模式（{}）· 读阶段 → 进战斗自动采样",
        elevated(),
        if secs == 0 {
            "直到对局结束".to_string()
        } else {
            format!("最多 {secs}s")
        }
    );

    // ① 类定位：**一趟**名字串扫描 + **一趟**槽扫描（旧版每个类各扫一遍，1~2 分钟）
    let names: &[&'static str] = &[
        "BattleController",
        "Scheduler",
        "UnitManager",
        "BattleLogger",
        "Enemy",
        "AutoChessGameManager",
        "AutoChessDataCenter",
        "AutoChessEnemyPreviewManager",
    ];
    let mut all = w::regions_module(h);
    all.extend_from_slice(&w::regions(h));
    let t = Instant::now();
    let raw = ascii_hits_multi(h, &all, names);
    let cands = classes_from_name_hits(h, &all, &raw);
    let mut picked: Vec<(&'static str, u64)> = Vec::new();
    for name in names {
        let mut pick = 0u64;
        let mut fallback = 0u64;
        for (n, c) in cands.iter() {
            if n != name {
                continue;
            }
            if fallback == 0 {
                fallback = *c;
            }
            let ns = w::rd_u64(h, *c as usize + 0x18)
                .and_then(|p| read_cstr(h, p, 128))
                .unwrap_or_default();
            if ns.starts_with("Torappu") {
                pick = *c;
                break;
            }
        }
        if pick == 0 {
            pick = fallback;
        }
        let _ = writeln!(out, "  {name} → 0x{pick:X}");
        if pick != 0 {
            picked.push((name, pick));
        }
    }
    let set: HashSet<u64> = picked.iter().map(|(_, c)| *c).collect();
    let _ = writeln!(
        out,
        "类定位用时 {} ms（名字串 {} 个 / 类 {} 个）",
        t.elapsed().as_millis(),
        raw.len(),
        picked.len()
    );
    if set.is_empty() {
        out.push_str("一个类都没找到\n");
        return out;
    }

    // ② 阶段驱动的主循环
    //
    // `secs == 0` = **一直跑到对局结束**（`END` 阶段 / 指针链丢了 60 s / 进程没了）。
    // 一局 45~55 min，所以这是默认用法；给正数就是「最多跑这么久」。
    let deadline = if secs == 0 {
        None
    } else {
        Some(t0 + Duration::from_secs(secs))
    };
    // 边跑边落盘的副本（提权进程的 stdout 被 PowerShell 缓冲，55 min 里看不到进度；
    // 路径由 `私有取证脚本` 通过环境变量 `BC_LIVE_LOG` 传进来）。
    let live = std::env::var("BC_LIVE_LOG").ok();
    let mut last_flush = Instant::now();
    let mut sd: Option<usize> = None;
    let mut next_sd_try = Instant::now();
    let mut sd_backoff = Duration::from_secs(5);
    let mut last_state = -999;
    let mut last_round = -999;
    let mut hints: Vec<(usize, usize)> = Vec::new();
    let mut cal = AttrCal::default();
    let mut battle_until = Instant::now();
    let mut pass_no = 0usize;
    let mut samples = 0usize;
    let mut iters = 0usize;
    let mut heap: Vec<(usize, usize)> = w::regions(h);
    let mut heap_at = Instant::now();
    let mut lost_since: Option<Instant> = None;
    loop {
        if let Some(d) = deadline {
            if Instant::now() >= d {
                break;
            }
        }
        iters += 1;
        // 区段表每 3 s 刷一次就够（`VirtualQueryEx` 要把整个地址空间走一遍，别每拍都走）
        if heap_at.elapsed() >= Duration::from_secs(3) {
            heap = w::regions(h);
            heap_at = Instant::now();
        }
        if sd.is_none() && Instant::now() >= next_sd_try {
            next_sd_try = Instant::now() + sd_backoff;
            sd_backoff = (sd_backoff * 2).min(Duration::from_secs(60));
            if let Some((found, _scope, _strings, _stat)) = scan_scope(h, &heap, &heap, None, None, 0, None, None, true) {
                if let Some(sva) = found.scene_addr {
                    if let Some(s) = find_battle_scene(h, sva, &heap) {
                        // **必须当场验一次链**：上一局残留的 `sd` 也能被找到，但它的链读不通。
                        // 不验就会「找到一个死的 → 当成链断 → 60 s 后收工」，把整局白让掉
                        // （2026-11-26 00:38 那次就是这么退出��）。
                        if read_chain(h, s).is_some() {
                            sd = Some(s);
                            lost_since = None;
                            sd_backoff = Duration::from_secs(5);
                            let _ = writeln!(
                                out,
                                "[+{:>6.1}s] 找到 AutoChessBattleSceneData 0x{s:X}（链已验通）",
                                t0.elapsed().as_secs_f32()
                            );
                        } else {
                            let _ = writeln!(
                                out,
                                "[+{:>6.1}s] 找到 0x{s:X} 但链读不通（多半是上一局的残留）→ 继续找",
                                t0.elapsed().as_secs_f32()
                            );
                        }
                    }
                }
            }
        }
        let mut phase: Option<i32> = None;
        let mut round: Option<i32> = None;
        if let Some(s) = sd {
            match read_chain(h, s) {
                Some(ch) => {
                    phase = Some(ch.state);
                    round = Some(ch.round);
                    lost_since = None;
                    if ch.state != last_state || ch.round != last_round {
                        let _ = writeln!(
                            out,
                            "[+{:>6.1}s] 阶段 state={}（{}）round={}",
                            t0.elapsed().as_secs_f32(),
                            ch.state,
                            phase_name(ch.state),
                            ch.round
                        );
                        last_state = ch.state;
                        last_round = ch.round;
                    }
                }
                None => {
                    let _ = writeln!(
                        out,
                        "[+{:>6.1}s] 指针链断了（换局 / 退对局）→ 重新找",
                        t0.elapsed().as_secs_f32()
                    );
                    sd = None;
                    lost_since.get_or_insert_with(Instant::now);
                    next_sd_try = Instant::now() + Duration::from_secs(3);
                    last_state = -999;
                }
            }
        }
        // 采样集合见 `phase_is_battle`：作战 4 / 联防 5 / Boss 6 / 结算 7 / 等待作战 100 / Boss 重开 104
        let in_battle = phase.map(phase_is_battle).unwrap_or(false);
        if in_battle {
            battle_until = Instant::now() + Duration::from_secs(3);
        }
        let sample = in_battle
            || Instant::now() < battle_until
            || (sd.is_none() && iters % 5 == 0);
        if sample {
            pass_no += 1;
            samples += census_pass(
                h, &picked, &set, &mut hints, &mut cal, &heap, pass_no, round, &mut out, t0,
            );
            std::thread::sleep(Duration::from_millis(600));
        } else {
            std::thread::sleep(Duration::from_millis(400));
        }
        // 每 5 s 把全文覆盖写到 live 副本（提权进程的 stdout 被缓冲，55 min 里看不到进度）
        if last_flush.elapsed() >= Duration::from_secs(5) {
            if let Some(p) = &live {
                let _ = std::fs::write(p, out.as_bytes());
            }
            last_flush = Instant::now();
        }
        if iters % 40 == 0 {
            let _ = writeln!(
                out,
                "[+{:>6.1}s] 仍在等：阶段={:?} round={:?} 已采样 {samples} 条",
                t0.elapsed().as_secs_f32(),
                phase,
                round
            );
        }
        // 「跑到对局结束」的收尾条件：**只认 END 与「游戏进程没了」**。
        // 不再用「链断 60 s」收工 —— 开局前/换局时链断是常态，用它收工会把整局白让掉。
        if deadline.is_none() {
            if phase == Some(8) {
                let _ = writeln!(out, "[+{:>6.1}s] 阶段 END：本局结束", t0.elapsed().as_secs_f32());
                break;
            }
            if iters % 150 == 0 && w::find_pid(GAME_EXE).is_none() {
                let _ = writeln!(
                    out,
                    "[+{:>6.1}s] 游戏进程没了 → 收工",
                    t0.elapsed().as_secs_f32()
                );
                break;
            }
        }
    }
    if let Some(p) = &live {
        let _ = std::fs::write(p, out.as_bytes());
    }
    if secs == 0 {
        let _ = writeln!(out, "\n结束：跑到对局结束，共采样 {samples} 条");
    } else {
        let _ = writeln!(out, "\n结束：{secs}s 内采样 {samples} 条");
    }
    out
}

/// `BattleController` 本体的紧凑一行（watch 模式每次采样打一条）。
#[cfg(target_os = "windows")]
fn dump_bc_compact(h: w::Handle, bc: usize, out: &mut String) {
    use std::fmt::Write as _;
    let state = w::rd_i32(h, bc + 0x220).unwrap_or(-1);
    let speed = w::rd_i32(h, bc + 0x228).unwrap_or(-1);
    let play = rd_f32(h, bc + 0x284).unwrap_or(f32::NAN);
    let sch = w::rd_u64(h, bc + 0x30).unwrap_or(0);
    let um = w::rd_u64(h, bc + 0x2B8).unwrap_or(0);
    let mut n = -1i32;
    let mut sample: Vec<String> = Vec::new();
    if um != 0 {
        let arr = w::rd_u64(h, um as usize + 0x10).unwrap_or(0);
        n = w::rd_i32(h, um as usize + 0x20).unwrap_or(-1);
        if arr != 0 && (0..=4096).contains(&n) {
            for i in 0..(n as usize).min(4) {
                let Some(u) = w::rd_u64(h, arr as usize + 0x20 + i * 8) else { continue };
                if u == 0 {
                    continue;
                }
                let id = w::rd_u64(h, u as usize + 0x148)
                    .and_then(|p| read_str(h, p))
                    .unwrap_or_default();
                let hp = w::rd_i64(h, u as usize + 0x40)
                    .map(fixed_to_f64)
                    .unwrap_or(f64::NAN);
                sample.push(format!("{id}:{hp:.0}"));
            }
        }
    }
    let spawned = if sch != 0 {
        w::rd_i32(h, sch as usize + 0x24).unwrap_or(-1)
    } else {
        -1
    };
    let _ = writeln!(
        out,
        "     state={state} speed={speed} play={play:.1}s spawned={spawned} enemies={n} | {}",
        sample.join("  ")
    );
}

/// **watch 模式**：BC 只在这几十秒的战斗里活着，所以不能「挑一个时刻跑一次」——
/// 要盯着它出现。每轮先在私有堆里找「klass == BC 类」的槽（`bc_score` ≥ 2 才认），
/// 找不到再退一步走 `Scheduler.m_battleController@0x130`；一出现就连续采样 6 拍。
#[cfg(target_os = "windows")]
pub fn probe_bc_watch(secs: u64) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    let Some(pid) = w::find_pid(GAME_EXE) else {
        return "没找到 Arknights.exe\n".into();
    };
    let Some(proc) = w::open(pid) else {
        return "打不开进程（要提权）\n".into();
    };
    let h = proc.handle;
    let _ = writeln!(
        out,
        "elevated={} pid={pid} 观察 {secs}s（BC 只在战斗那几十秒里活；现在进一局战斗）",
        elevated()
    );
    let mut all = w::regions_module(h);
    all.extend_from_slice(&w::regions(h));
    let mut classes = class_from_name_near(h, &all, "BattleController");
    classes.sort_unstable();
    let Some(&cls) = classes.first() else {
        out.push_str("没找到 BattleController 类\n");
        return out;
    };
    let _ = writeln!(out, "BC 类 0x{cls:X}");

    // 备用探测：`Scheduler.m_battleController@0x130`（对「BC 类指针不是这一个」也管用）。
    let mut sched_cls: Option<u64> = None;
    let mut scs = class_from_name_near(h, &all, "Scheduler");
    scs.sort_unstable();
    for &c in &scs {
        let ns = w::rd_u64(h, c as usize + 0x18)
            .and_then(|p| read_cstr(h, p, 96))
            .unwrap_or_default();
        if ns == "Torappu.Battle" {
            sched_cls = Some(c);
            break;
        }
    }
    let _ = writeln!(out, "备用探测 Scheduler 类 {:?}", sched_cls.map(|c| format!("0x{c:X}")));

    let start = Instant::now();
    let mut seen = 0usize;
    let mut passes = 0usize;
    while start.elapsed().as_secs() < secs {
        passes += 1;
        let heap = w::regions(h);
        let mut hit: Option<(usize, bool)> = None;
        for &a in &instances_of_class(h, &heap, cls, 50_000) {
            if bc_score(h, a) >= 2 {
                hit = Some((a, true));
                break;
            }
        }
        if hit.is_none() {
            if let Some(sc) = sched_cls {
                for &s in &instances_of_class(h, &heap, sc, 50_000) {
                    let bc = w::rd_u64(h, s + 0x130).unwrap_or(0) as usize;
                    if bc_score(h, bc) >= 2 {
                        hit = Some((bc, false));
                        break;
                    }
                }
            }
        }
        match hit {
            Some((bc, direct)) => {
                seen += 1;
                let _ = writeln!(
                    out,
                    "\n[+{:>5.1}s] BC 0x{bc:X}（{}，第 {seen} 次）",
                    start.elapsed().as_secs_f32(),
                    if direct { "类指针直命" } else { "Scheduler→BC" }
                );
                for _ in 0..6 {
                    dump_bc_compact(h, bc, &mut out);
                    std::thread::sleep(Duration::from_millis(400));
                }
            }
            None => {
                if passes % 3 == 0 {
                    let _ = writeln!(
                        out,
                        "[+{:>5.1}s] 还没见到 BC（扫了 {passes} 轮，{} 段堆）",
                        start.elapsed().as_secs_f32(),
                        heap.len()
                    );
                }
            }
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    let _ = writeln!(out, "\n结束：{secs}s 内见到 BC {seen} 次（{passes} 轮扫描）");
    out
}

/// `BattleController` 本体的校验：`state ∈ 0..=3` + 三个指针的类名（`Scheduler` / `LevelData` /
/// `UnitManager`），每项 1 分。
///
/// 为什么必须有它：`instances_of_class` 与静态槽只证明「某个 8 字节槽 == 类指针」，
/// 而泛型的 `rgctx_data` 里也会出现类指针（2026-11-25 实测：`parent+0xB8` 是 `rgctx_data`，
/// `data[0]` 正好是类型实参 `BattleController` 的类指针，形状与「static_fields + 0」一模一样）。
/// 只有按字段反证才分得清「类指针」与「真对象」。
#[cfg(target_os = "windows")]
fn bc_score(h: w::Handle, addr: usize) -> i32 {
    let st = w::rd_i32(h, addr + 0x220).unwrap_or(-1);
    let cls_of = |o: usize| {
        w::class_name(h, w::rd_u64(h, addr + o).unwrap_or(0)).unwrap_or_default()
    };
    (0..=3).contains(&st) as i32
        + (cls_of(0x30) == "Scheduler") as i32
        + (cls_of(0x158) == "LevelData") as i32
        + (cls_of(0x2B8) == "UnitManager") as i32
}

/// 把 `AutoChessGameManager` 的两条下游打出来：`dataCenter@0x40` 与 `enemyPreviewer@0x88`（现构建）。
/// 返回 `(dataCenter, previewItems)`，供 `VERDICT` 一行用。
#[cfg(target_os = "windows")]
fn dump_autochess_manager(h: w::Handle, gm: usize, out: &mut String) -> (u64, i32) {
    use std::fmt::Write as _;
    let dc = w::rd_u64(h, gm + GM_DATA_CENTER_OFF).unwrap_or(0);
    // 现构建 enemyPreviewer@0x88（旧 dump 0x80）；别与 levelEnemyManager@0x80 混了
    let pv = w::rd_u64(h, gm + 0x88).unwrap_or(0);
    let _ = writeln!(
        out,
        "   AutoChessGameManager 0x{gm:X}：dataCenter 0x{dc:X}，previewer 0x{pv:X}"
    );
    if dc != 0 {
        let d = dc as usize;
        let str_at = |off: usize| -> String {
            w::rd_u64(h, d + off)
                .and_then(|p| read_str(h, p))
                .unwrap_or_default()
        };
        let bonds = w::rd_u64(h, d + 0x58).unwrap_or(0);
        let _ = writeln!(
            out,
            "   DataCenter：round={} mode={:?} boss={:?} hidden={:?} seed={} 禁用盟约 {} 条 forceEnd={}",
            w::rd_i32(h, d + 0x38).unwrap_or(-1),
            str_at(0x50),
            str_at(0x60),
            str_at(0x68),
            w::rd_i32(h, d + 0x98).unwrap_or(-1),
            list_items(h, bonds, 64).len(),
            w::rd_i64(h, d + 0x70).unwrap_or(0)
        );
        let _ = writeln!(
            out,
            "   selfBattle@0x78 0x{:X} · helpBattle@0x80 0x{:X} · bossRoundInfo@0x90 0x{:X}",
            w::rd_u64(h, d + 0x78).unwrap_or(0),
            w::rd_u64(h, d + 0x80).unwrap_or(0),
            w::rd_u64(h, d + 0x90).unwrap_or(0)
        );
    }
    let mut items = -1i32;
    if pv != 0 {
        let list = w::rd_u64(h, pv as usize + 0x30).unwrap_or(0);
        let n = if list == 0 {
            -1
        } else {
            w::rd_i32(h, list as usize + 0x18).unwrap_or(-1)
        };
        let arr = if list == 0 {
            0
        } else {
            w::rd_u64(h, list as usize + 0x10).unwrap_or(0)
        };
        items = n;
        let _ = writeln!(
            out,
            "   Previewer：m_previewEnemyData@0x30 列表 0x{list:X}，{n} 条（元素是值类型，步长 0x20）"
        );
        if arr != 0 && (0..=512).contains(&n) {
            for i in 0..(n as usize).min(12) {
                let it = arr as usize + 0x20 + i * 0x20;
                let w0 = w::rd_u64(h, it).unwrap_or(0);
                let delay = rd_f32(h, it).unwrap_or(f32::NAN);
                let row = w::rd_i32(h, it + 4).unwrap_or(-1);
                let col = w::rd_i32(h, it + 8).unwrap_or(-1);
                let key = w::rd_u64(h, it + 0x10)
                    .and_then(|p| read_str(h, p))
                    .unwrap_or_default();
                let cnt = w::rd_i32(h, it + 0x18).unwrap_or(-1);
                let _ = writeln!(
                    out,
                    "     [{i}] {key:?} ×{cnt} delay={delay:.2}s 格=({row},{col})  raw[0]=0x{w0:016X}"
                );
            }
        }
    }
    (dc, items)
}

/// 不依赖 `BattleController` 的 AutoChess 锚点：按类名找 `AutoChessGameManager`，
/// 在堆里找出现它的槽，再用 `dataCenter` / `previewer` / `round` 三项字段反证（≥2 分才认）。
/// 返回 `(manager, dataCenter, previewItems)`。
///
/// 为什么要单独一条：**准备阶段没有 `BattleController`**（2026-11-25 实测：类在、实例 0 个），
/// 而玩家最需要 HUD 的时刻恰恰是准备阶段。
#[cfg(target_os = "windows")]
fn probe_autochess_anchor(
    h: w::Handle,
    images: &[(usize, usize)],
    heap: &[(usize, usize)],
    out: &mut String,
) -> (usize, u64, i32) {
    use std::fmt::Write as _;
    let mut ac_gm = 0usize;
    let mut ac_dc = 0u64;
    let mut ac_items = -1i32;
    let mut needle = b"AutoChessGameManager".to_vec();
    needle.push(0);
    let raw = ascii_hits(h, images, &needle).len();
    let mut ac_classes = class_from_name_near(h, images, "AutoChessGameManager");
    if ac_classes.is_empty() && raw > 0 {
        // 串在、但 ±64 MB 内没找到指向它的槽 → 退一步做全镜像扫（慢几秒，但有结论）
        ac_classes = class_from_name(h, images, "AutoChessGameManager");
    }
    ac_classes.sort_unstable();
    let _ = writeln!(
        out,
        "\n②d `AutoChessGameManager` 类候选：{} 个（名字串命中 {raw} 个，不依赖 BC）",
        ac_classes.len()
    );
    for &cls in &ac_classes {
        let ns = w::rd_u64(h, cls as usize + 0x18)
            .and_then(|p| read_cstr(h, p, 96))
            .unwrap_or_default();
        let _ = writeln!(out, "   cls=0x{cls:X} namespace={ns:?}");
    }
    let Some(&cls) = ac_classes.first() else {
        return (ac_gm, ac_dc, ac_items);
    };
    let found = instances_of_class(h, heap, cls, 50_000);
    let _ = writeln!(out, "   私有堆里出现 cls 的槽：{} 个（逐个按字段反证）", found.len());
    let mut best = (0i32, 0usize);
    let mut shown = 0usize;
    for &a in &found {
        let d = w::rd_u64(h, a + 0x38).unwrap_or(0);
        let pv = w::rd_u64(h, a + 0x80).unwrap_or(0);
        let dcn = w::class_name(h, d).unwrap_or_default();
        let pvn = w::class_name(h, pv).unwrap_or_default();
        let round = if d == 0 {
            -1
        } else {
            w::rd_i32(h, d as usize + 0x38).unwrap_or(-1)
        };
        let sc = (dcn == "AutoChessDataCenter") as i32
            + (pvn == "AutoChessEnemyPreviewManager") as i32
            + (0..=15).contains(&round) as i32;
        if sc > best.0 {
            best = (sc, a);
        }
        if shown < 8 || sc >= 2 {
            shown += 1;
            let _ = writeln!(
                out,
                "   0x{a:X} dataCenter={dcn} previewer={pvn} round={round} → 得分 {sc}/3"
            );
        }
    }
    if found.len() > shown {
        let _ = writeln!(out, "   …… 其余 {} 条（得分 0）省略", found.len() - shown);
    }
    if best.0 >= 2 {
        ac_gm = best.1;
        let _ = writeln!(out, "   → 选 0x{ac_gm:X}（得分 {}/3）", best.0);
        let (d, n) = dump_autochess_manager(h, ac_gm, out);
        ac_dc = d;
        ac_items = n;
    } else {
        out.push_str("   → 没有候选像 AutoChessGameManager（得分 < 2）\n");
    }
    (ac_gm, ac_dc, ac_items)
}

/// 探针：跑一次「扫 + 打印」，可选再点读 `poll_secs` 秒并打印变化。
///
/// 它只给 `examples/rounds_probe.rs` 用（**必须提权跑**）—— 正式链路走 `start()`。
#[cfg(target_os = "windows")]
pub fn probe(poll_secs: u64) -> String {
    let mut out = String::new();
    out.push_str(&format!("elevated={}\n", elevated()));
    let Some(pid) = w::find_pid(GAME_EXE) else {
        out.push_str("没找到 Arknights.exe\n");
        return out;
    };
    let Some(proc) = w::open(pid) else {
        out.push_str(&format!("OpenProcess 失败（pid={pid}）—— 要提权跑\n"));
        return out;
    };
    out.push_str(&format!("pid={pid}\n"));
    let t0 = Instant::now();
    // 探针：① 单线程全量 ② 多线程全量 ③ 区域提示重扫 —— 三个数放一起才是可比的口径
    // （heap 大小随游戏状态变，跨次运行比没有意义）。
    let one = {
        // SAFETY：只是本进程内的环境变量读写，探针单线程调用
        std::env::set_var("ROUNDS_SCAN_THREADS", "1");
        let t = Instant::now();
        let mut st = ScanStat::default();
    let mut none_strings = None;
    let r = scan(proc.handle, 0, None, None, &mut none_strings, None, None, true, false, &mut st);
        let ms = t.elapsed().as_millis();
        std::env::remove_var("ROUNDS_SCAN_THREADS");
        (r, ms)
    };
    let t_multi = Instant::now();
    let mut st = ScanStat::default();
    let mut none_strings2 = None;
    let multi = scan(proc.handle, 0, None, None, &mut none_strings2, None, None, true, false, &mut st);
    let multi_ms = t_multi.elapsed().as_millis();
    out.push_str(&format!(
        "单线程全量：{} ms ／ 多线程全量：{} ms ／ 区域提示：见下\n",
        one.1, multi_ms
    ));

    let found = match multi {
        Some((f, hint, strings, _stat)) => {
            let t1 = Instant::now();
            let mut st2 = ScanStat::default();
            let mut cached_strings = Some(strings);
            let again = scan(proc.handle, 0, None, None, &mut cached_strings, Some(&hint), None, true, false, &mut st2);
            let hint_ms = t1.elapsed().as_millis();
            out.push_str(&format!(
                "区域提示重扫：{hint_ms} ms（提示 {} 段 / {:.1} MB）\n",
                hint.len(),
                hint.iter().map(|(_, s)| *s as f64).sum::<f64>() / 1e6
            ));
            match again {
                Some((f2, _, _, _)) => out.push_str(&format!(
                    "两次结果：场景 {:?} vs {:?} / 状态 {:?} vs {:?}\n",
                    f.scene_addr,
                    f2.scene_addr,
                    f.status_addr,
                    f2.status_addr
                )),
                None => out.push_str("区域提示重扫没命中（会回退全量）\n"),
            }
            f
        }
        None => {
            out.push_str(&format!("扫完 {} ms，没找到本局对象（要先进对局）\n", t0.elapsed().as_millis()));
            return out;
        }
    };
    out.push_str(&format!("扫完 {} ms\n", t0.elapsed().as_millis()));
    out.push_str(&format!(
        "战场状态对象={:?}  自战回合状态对象={:?}\n",
        found.status_addr.map(|a| format!("0x{a:X}")),
        found.self_addr.map(|a| format!("0x{a:X}"))
    ));
    out.push_str(&format!(
        "场景数据对象={:?}  {:?}\n",
        found.scene_addr.map(|a| format!("0x{a:X}")),
        found.scene.as_ref().map(|s| format!(
            "mode={:?} boss={:?} hidden={:?} selfIndex={} banned({})={:?}",
            s.mode_id,
            s.boss_id,
            s.hidden_boss_id,
            s.self_index,
            s.banned_bonds.len(),
            s.banned_bonds
        ))
    ));
    let mut last = String::new();
    let deadline = Instant::now() + Duration::from_secs(poll_secs.max(1));
    loop {
        let table: BTreeMap<u32, Vec<LiveRound>> = BTreeMap::new();
        let mut status = found.status_addr.and_then(|a| read_status(proc.handle, a));
        if let (Some(st), Some((total, killed, escaped))) =
            (&mut status, found.self_addr.and_then(|a| read_self(proc.handle, a)))
        {
            st.self_total = total;
            st.self_killed = killed;
            st.self_escaped = escaped;
        }
        let sig = format!(
            "{}|{}",
            serde_json::to_string(&table).unwrap_or_default(),
            serde_json::to_string(&status).unwrap_or_default()
        );
        if sig != last {
            last = sig;
            if let Some(st) = &status {
                out.push_str(&format!(
                    "STATUS state={} round={} forceEnd={} players={} escaped={} self={}/{}/{} addr={}\n",
                    st.state,
                    st.round,
                    st.force_end,
                    st.players
                        .iter()
                        .map(|p| format!("u{}:hp{}/lv{}", p.uid, p.hp, p.shop_lv))
                        .collect::<Vec<_>>()
                        .join(","),
                    st.escaped,
                    st.self_total,
                    st.self_killed,
                    st.self_escaped,
                    st.addr
                ));
            }
            out.push_str(&render(&table));
        }
        if Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(POLL_MS));
    }
    out
}

#[cfg(not(target_os = "windows"))]
pub fn probe(_poll_secs: u64) -> String {
    "这个平台读不了游戏内存\n".into()
}

#[cfg(not(target_os = "windows"))]
pub fn probe_bc() -> String {
    "这个平台读不了游戏内存\n".into()
}

#[cfg(not(target_os = "windows"))]
pub fn probe_bc_watch(_secs: u64) -> String {
    "这个平台读不了游戏内存\n".into()
}

#[cfg(not(target_os = "windows"))]
pub fn probe_battle_census(_secs: u64) -> String {
    "这个平台读不了游戏内存\n".into()
}

#[cfg(not(target_os = "windows"))]
pub fn probe_auto(_secs: u64) -> String {
    "这个平台读不了游戏内存\n".into()
}

// ---------------------------------------------------------------------------
// 探针：**准备阶段**能读到什么（2026-11-24）
// ---------------------------------------------------------------------------
//
// 背景：正式链路以「15 回合出怪表」为锚点，表没建就整轮放弃 —— 准备阶段（第 1 回合之前）
// 于是显示「内存·无表」，连阶段 / 盟约都不读。这一版要验证的假设是：
// **服务端在匹配成功那一刻就推了 `AutoChessBattleAllStateSyncData`，客户端镜像（`AutoChessServiceBattleInfo`
// → `AutoChessBattleSceneData` → 各 module）在准备阶段就已经有值**，所以换一个锚点就能读到。
//
// 本探针只做三件事（都只读）：
//   ① 堆里找 `mode_` / `band_` / `level_act` / `boss_` 前缀的 il2cpp String；
//   ② 找值等于这些 String 首址的 8 字节槽 → 反推「哪个对象持有它」（试几个常见字段偏移）；
//   ③ 按 `Il2CppClass::name` 认类，认识的就把字段打出来（含 `AutoChessServiceBattleInfo` 的整条链）。
//
// 用法见 `src-tauri/examples/scene_probe.rs` 与 `scripts/probe_scene.ps1`（**必须提权**）。

/// 探针要找的字符串前缀（都是**值**的前缀，不是类名）：modeId / bandId / stageId / bossId。
#[cfg(target_os = "windows")]
const SCENE_NEEDLES: [&str; 4] = ["mode_", "band_", "level_act", "boss_"];

/// 认得出就打印的类名（`Il2CppClass::name`，不带命名空间）。
#[cfg(target_os = "windows")]
const SCENE_TARGETS: [&str; 8] = [
    "AutoChessServiceBattleInfo",
    "SceneGameData",
    "AutoChessBattleSceneData",
    "AutoChessBattleSceneStatus",
    "StaticScenePlayerData",
    "RunTimeScenePlayerData",
    "SceneStateData",
    "AutoChessBattlePreparationStatus",
];

#[cfg(target_os = "windows")]
fn utf16le_needle(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect()
}

/// 堆里所有以某个前缀开头的 il2cpp `String` → 对象首址（`+20` 是字符数据）。
#[cfg(target_os = "windows")]
fn prefix_strings_in(
    handle: w::Handle,
    part: &[(usize, usize)],
    needles: &[Vec<u8>],
) -> Vec<u64> {
    let mut buf = vec![0u8; CHUNK];
    let mut out = Vec::new();
    for &(base, size) in part {
        let mut off = 0usize;
        while off < size {
            let n = CHUNK.min(size - off);
            let Some(got) = w::read(handle, base + off, &mut buf[..n]) else {
                off += n;
                continue;
            };
            for i in 0..got {
                let hit = needles
                    .iter()
                    .any(|nd| i + nd.len() <= got && buf[i] == nd[0] && &buf[i..i + nd.len()] == &nd[..]);
                if hit {
                    let va = (base + off + i) as u64;
                    if va > STR_HEADER {
                        out.push(va - STR_HEADER);
                    }
                }
            }
            off += n;
        }
    }
    out
}

/// 读一个 il2cpp String（空串 / 读不到 → `None`）。
#[cfg(target_os = "windows")]
fn read_str(h: w::Handle, va: u64) -> Option<String> {
    if va == 0 {
        return None;
    }
    let mut buf = [0u8; 256];
    w::decode_string(h, va, &mut buf)
}

/// 读一段 ASCII `const char*`（`Il2CppClass.namespaze` 这类），读完验可打印字符 ——
/// 类指针可能是垃圾，跟着读到的「namespace」也就可能是任意字节（同 `class_name` 的口径）。
#[cfg(target_os = "windows")]
fn read_cstr(h: w::Handle, va: u64, max: usize) -> Option<String> {
    if va == 0 || !(0x1_0000..0x8000_0000_0000).contains(&va) {
        return None;
    }
    let mut buf = vec![0u8; max];
    let got = w::read(h, va as usize, &mut buf)?;
    let end = buf[..got].iter().position(|&c| c == 0)?;
    if end == 0 || !buf[..end].iter().all(|&c| (0x20..0x7f).contains(&c)) {
        return None;
    }
    Some(String::from_utf8_lossy(&buf[..end]).to_string())
}

/// `Torappu.FP` = **Q32.32 定点**（`FP_ONE = 2^32`），不是 float ——
/// ArkFramework 的 `kFixedPointOneRaw = 4294967296` 与 timer 的 `fp_to_float` 同一口径。
#[cfg(target_os = "windows")]
fn fixed_to_f64(raw: i64) -> f64 {
    raw as f64 / 4_294_967_296.0
}

#[cfg(target_os = "windows")]
fn rd_f32(h: w::Handle, va: usize) -> Option<f32> {
    let mut b = [0u8; 4];
    let got = w::read(h, va, &mut b)?;
    if got < 4 {
        return None;
    }
    Some(f32::from_le_bytes(b))
}

/// 出怪排期里的键**必须是敌人 id**：图鉴 1836 条 id 全部是 `enemy_*`，没有例外。
///
/// 为什么要验：**两个来源都可能给出非敌人字符串** ——
///   · 指针链那份 `SceneRoundEnemyData.roundEnemies` 只按偏移读字符串，读错一个字就是任意文本；
///   · 扫堆那份用「字符串地址缓存」匹配，缓存跨局复用，地址被回收后重新分配的内容可能不是 `enemy_*`
///     （`decode_string` 只解码、不验前缀）。
/// 实机反例（2026-11-25 01:2x，第 1 回合）：界面上多出 `baseForceLevel ×2` / `epDamageResistance ×2`
/// 两张空卡（战力 ? / 生命 — / 攻击 —）—— 那是 `EnemyDatabase.AttributesData` 的**字段名**，
/// 玩家看到的就是「这俩是什么东西」。拦在这里，宁可这一条不画。
#[cfg(target_os = "windows")]
fn is_enemy_key(k: &str) -> bool {
    let b = k.as_bytes();
    b.len() > 6
        && b.starts_with(b"enemy_")
        && b.iter()
            .all(|c| c.is_ascii_alphanumeric() || *c == b'_' || *c == b'-')
}

/// `List<T>`：`_items@0x10`（数组）、`_size@0x18`；数组数据在 `+0x20`。
#[cfg(target_os = "windows")]
fn list_items(h: w::Handle, list_va: u64, max: usize) -> Vec<u64> {
    crate::memread::list_items(&LiveMem(h), list_va, max)
}

/// `List<int>`：和 `List<T>` 同一套头（`_items@0x10` / `_size@0x18`，数组数据在 `+0x20`），
/// 但元素是**裸 int32、步长 4**（`List<T>` 那套按 8 字节读会把两个 int 拼成一个）。
///
/// 用它读的只有 `CharChess.equipSlots`（「这件装备装在哪只干员身上」）。
#[cfg(target_os = "windows")]
fn list_i32(h: w::Handle, list_va: u64, max: usize) -> Vec<i32> {
    crate::memread::list_i32(&LiveMem(h), list_va, max)
}

/// **站位表** → `[(instId, position, direction)]`（ADR-0107 / ADR-0245）。
///
/// 客户端 `PlayerBattleData.chessPositionInfos@0x28` / 服务端 prep 条目 `positions@0x40` 是
/// **同一个类**（`ChessPositionInfo`）：`instId@0x10 · position@0x14 · chessType@0x18 · direction@0x1C`。
/// `position` / `direction` 都**按原值返回，不过滤**：`position` 非负 = 上阵、负数 = 备战区；
/// `direction` 只留给记录，界面不解释。
///
/// 只收 `instId > 0` 且不重复的条目 —— 指错对象时宁可空着（空表 = 「没读到」，
/// 界面会退回老口径），也不把垃圾当站位。
#[cfg(target_os = "windows")]
fn positions_of_list(h: w::Handle, lp: u64) -> Vec<(i32, i32, i32)> {
    let mut out: Vec<(i32, i32, i32)> = Vec::new();
    for p in list_items(h, lp, 64) {
        let p = p as usize;
        let (Some(inst), Some(pos)) = (w::rd_i32(h, p + 0x10), w::rd_i32(h, p + 0x14)) else {
            continue;
        };
        // 朝向与 position 同一条：读不到就留 -1，不因为朝向没读到而丢掉这条 position。
        let direction = w::rd_i32(h, p + 0x1C).unwrap_or(-1);
        if inst <= 0 || out.iter().any(|(i, _, _)| *i == inst) {
            continue;
        }
        out.push((inst, pos, direction));
    }
    out
}

/// `Dictionary<int, T>`：`Entry` 24 字节（`hashCode@0 · next@4 · key@8 · value@0x10`）。
///
/// 字段布局**不要写死**：这台机器上实测是 `buckets@0x10 · count@0x18 · version@0x1C ·
/// freeList@0x20 · freeCount@0x24 · comparer@0x28 · keys@0x30 · values@0x38 · entries@0x40`
/// （2026-11-24 探针反推）；别的版本又是 `entries@0x18 · count@0x20`。
/// count 试两个位置，entries 在 `+0x18..=+0x50` 里逐个指针试，并且逐条验（键小、值是指针）。
/// 实现与其余 List / Dictionary 读取器都在 `memread.rs`（ADR-0212）。
#[cfg(target_os = "windows")]
fn dict_entries(h: w::Handle, dict_va: usize, max: usize) -> Vec<(i32, u64)> {
    crate::memread::dict_entries(&LiveMem(h), dict_va, max)
}

/// 字典读不出来时把前几个字打出来 —— 便于判断是「布局猜错了」还是「根本还没填」。
/// 2026-11-24 实测这台机器上是 `buckets@0x10 · count@0x18 · version@0x1C · entries@0x28`，
/// 所以这里把 +0x10~+0x48 全打一遍，并把两个「像数组」的指针各自探一下。
#[cfg(target_os = "windows")]
fn dict_raw(h: w::Handle, dict_va: usize) -> String {
    let g = |off: usize| w::rd_u64(h, dict_va + off).unwrap_or(0);
    let mut out = String::from("raw:");
    for off in (0x10..=0x48).step_by(8) {
        out.push_str(&format!(" +{off:#x}=0x{:X}", g(off)));
    }
    for off in [0x18usize, 0x28] {
        let p = g(off);
        if p > 0x1_0000 {
            let len = w::rd_i32(h, p as usize + 0x18);
            let first = w::rd_u64(h, p as usize + 0x20).unwrap_or(0);
            let second = w::rd_u64(h, p as usize + 0x28).unwrap_or(0);
            out.push_str(&format!(" | +{off:#x}→0x{p:X} len@+0x18={len:?} w0=0x{first:X} w1=0x{second:X}"));
        }
    }
    out
}

/// `SceneGameData`：`modeId@0x10 bossId@0x18 hiddenBossId@0x20 stageSeed@0x28 selfIndex@0x2C bannedBonds@0x30`。
#[cfg(target_os = "windows")]
fn dump_scene_game_data(h: w::Handle, va: usize) -> String {
    let g = |off: usize| w::rd_u64(h, va + off).unwrap_or(0);
    let banned: Vec<String> = list_items(h, g(0x30), 40)
        .into_iter()
        .map(|s| read_str(h, s).unwrap_or_else(|| format!("0x{s:X}")))
        .collect();
    format!(
        "modeId={:?} bossId={:?} hiddenBossId={:?} stageSeed={} selfIndex={} bannedBonds({})={:?}",
        read_str(h, g(0x10)),
        read_str(h, g(0x18)),
        read_str(h, g(0x20)),
        w::rd_i32(h, va + 0x28).unwrap_or(-1),
        w::rd_i32(h, va + 0x2C).unwrap_or(-1),
        banned.len(),
        banned
    )
}

/// `StaticScenePlayerData`：`index@0x10 uid@0x18 bandId@0x20 squadSlots@0x28 playerCard@0x30`。
#[cfg(target_os = "windows")]
fn dump_static_player(h: w::Handle, va: usize) -> String {
    let card = w::rd_u64(h, va + 0x30).unwrap_or(0) as usize;
    let (nick, level) = if card != 0 {
        (
            read_str(h, w::rd_u64(h, card + 0x10).unwrap_or(0)),
            w::rd_i32(h, card + 0x38).unwrap_or(-1),
        )
    } else {
        (None, -1)
    };
    format!(
        "index={} uid={:?} bandId={:?} 昵称={:?} 等级={}",
        w::rd_i32(h, va + 0x10).unwrap_or(-1),
        read_str(h, w::rd_u64(h, va + 0x18).unwrap_or(0)),
        read_str(h, w::rd_u64(h, va + 0x20).unwrap_or(0)),
        nick,
        level
    )
}

/// `RunTimeScenePlayerData` 的**布阵明细**：走的是正式读取路径（`read_player_battle`），
/// 所以探针跑通 = 生产代码那条路也跑通（棋子 id / 站位 / 盟约人数全打出来）。
#[cfg(target_os = "windows")]
fn dump_board(h: w::Handle, va: usize) -> String {
    let pbd = w::rd_u64(h, va + 0x30).unwrap_or(0) as usize;
    let (chess, bonds) = read_player_battle(h, pbd);
    let faces: Vec<String> = chess
        .iter()
        .map(|c| format!("{}@{}{}", c.id, c.pos, if c.kind > 0 { "·装" } else { "" }))
        .collect();
    let lines: Vec<String> = bonds
        .iter()
        .map(|b| format!("{}({}层/{}人{})", b.id, b.stack, b.chars, if b.active { "·激活" } else { "" }))
        .collect();
    format!("布阵({})={:?} 盟约({})={:?}", chess.len(), faces, bonds.len(), lines)
}

/// `RunTimeScenePlayerData`：hp / 金币 / 商店等级 / 棋子 / **盟约**（`playerBondStatus`）。
#[cfg(target_os = "windows")]
fn dump_runtime_player(h: w::Handle, va: usize) -> String {
    let pbd = w::rd_u64(h, va + 0x30).unwrap_or(0) as usize;
    let mut bonds: Vec<String> = Vec::new();
    if pbd != 0 {
        for b in list_items(h, w::rd_u64(h, pbd + 0x30).unwrap_or(0), 40) {
            let id = read_str(h, w::rd_u64(h, b as usize + 0x10).unwrap_or(0))
                .unwrap_or_else(|| "?".into());
            bonds.push(format!(
                "{id}({}层/{}人{})",
                w::rd_i32(h, b as usize + 0x18).unwrap_or(-1),
                w::rd_i32(h, b as usize + 0x1C).unwrap_or(-1),
                if w::rd_i32(h, b as usize + 0x20).unwrap_or(0) != 0 {
                    "·激活"
                } else {
                    ""
                }
            ));
        }
    }
    format!(
        "index={} hp={} 金币={} 商店={} 上场上限={} state={} 在线={} 棋子={} 盟约({})={:?}",
        w::rd_i32(h, va + 0x10).unwrap_or(-1),
        w::rd_i32(h, va + 0x14).unwrap_or(-1),
        w::rd_i32(h, va + 0x20).unwrap_or(-1),
        w::rd_i32(h, va + 0x1C).unwrap_or(-1),
        w::rd_i32(h, va + 0x24).unwrap_or(-1),
        w::rd_i32(h, va + 0x28).unwrap_or(-1),
        w::rd_i32(h, va + 0x2C).unwrap_or(-1) != 0,
        if pbd != 0 {
            list_items(h, w::rd_u64(h, pbd + 0x10).unwrap_or(0), 99).len()
        } else {
            0
        },
        bonds.len(),
        bonds
    )
}

/// `SceneStateData`：`state@0x10 round@0x14 forceEndTime@0x18 obIndex@0x20`。
#[cfg(target_os = "windows")]
fn dump_scene_state(h: w::Handle, va: usize) -> String {
    format!(
        "state={} round={} forceEndTime={} obIndex={}",
        w::rd_i32(h, va + 0x10).unwrap_or(-1),
        w::rd_i32(h, va + 0x14).unwrap_or(-1),
        w::rd_i64(h, va + 0x18).unwrap_or(0),
        w::rd_i32(h, va + 0x20).unwrap_or(-1),
    )
}

/// `AutoChessBattleSceneData`：12 个 module，各 `data@0x18`。
#[cfg(target_os = "windows")]
fn dump_scene_data(h: w::Handle, sd: usize, out: &mut String) {
    let mods: [(usize, &str); 12] = [
        (0x10, "sceneGameData"),
        (0x18, "playerStaticData"),
        (0x20, "roundEnemyData"),
        (0x28, "sceneStateData"),
        (0x30, "playerRunTimeData"),
        (0x38, "prepareStateData"),
        (0x40, "spPrepareStateData"),
        (0x48, "selfBattleData"),
        (0x50, "helpBattleData"),
        (0x58, "bossBattleData"),
        (0x60, "settleData"),
        (0x68, "bossRoundInfo"),
    ];
    for (off, label) in mods {
        let m = w::rd_u64(h, sd + off).unwrap_or(0) as usize;
        if m == 0 {
            out.push_str(&format!("  {label:<20} = 0\n"));
            continue;
        }
        let data = w::rd_u64(h, m + 0x18).unwrap_or(0) as usize;
        let cls = w::class_name(h, w::rd_u64(h, m).unwrap_or(0)).unwrap_or_default();
        out.push_str(&format!(
            "  {label:<20} module=0x{m:X}({cls}) data=0x{data:X}\n"
        ));
        if data == 0 {
            continue;
        }
        match label {
            "sceneGameData" => out.push_str(&format!("      {}\n", dump_scene_game_data(h, data))),
            "sceneStateData" => out.push_str(&format!("      {}\n", dump_scene_state(h, data))),
            "playerStaticData" => {
                let dict = w::rd_u64(h, data + 0x10).unwrap_or(0) as usize;
                dump_dict_int_objects(h, dict, "StaticScenePlayerData", "静态玩家", out);
                // 两种布局并排打：`dict_entries` 是探针反推的那套，`dict_ref_entries` 是
                // `il2cpp.h` 里 Dictionary<int,T> 的字段顺序（ADR-0047 §4 的判据）。
                let canon = dict_ref_entries(h, dict, 8);
                out.push_str(&format!("      （il2cpp.h 布局）{} 条\n", canon.len()));
                for (k, v) in &canon {
                    out.push_str(&format!("      [canon {k}] {}\n", dump_static_player(h, *v as usize)));
                }
                let rows = dict_entries(h, dict, 8);
                if rows.is_empty() && dict != 0 {
                    out.push_str(&format!("      （字典没读出条目）{}\n", dict_raw(h, dict)));
                }
                for (k, v) in rows {
                    out.push_str(&format!("      [{k}] {}\n", dump_static_player(h, v as usize)));
                }
            }
            "playerRunTimeData" => {
                let dict = w::rd_u64(h, data + 0x10).unwrap_or(0) as usize;
                dump_dict_int_objects(h, dict, "RunTimeScenePlayerData", "玩家运行时", out);
                out.push_str("      （按实机确认的布局 dict_pairs 再读一遍）\n");
                for (k, v) in dict_pairs(h, dict, 8) {
                    out.push_str(&format!("        [{k}] @0x{v:X}\n"));
                    for off in (0x10..=0x40).step_by(8) {
                        out.push_str(&format!("           +{off:#x}=0x{:X}\n", w::rd_u64(h, v as usize + off).unwrap_or(0)));
                    }
                    for off in (0x10..=0x30).step_by(4) {
                        if let Some(n) = w::rd_i32(h, v as usize + off) {
                            out.push_str(&format!("           +{off:#x}(i32)={n}\n"));
                        }
                    }
                    out.push_str(&format!("           布阵：{}\n", dump_board(h, v as usize)));
                    probe_lists(h, v as usize, "棋子/盟约线索", out);
                }
                // 两种布局并排打：`dict_entries` 是探针反推的那套，`dict_ref_entries` 是
                // `il2cpp.h` 里 Dictionary<int,T> 的字段顺序（ADR-0047 §4 的判据）。
                let canon = dict_ref_entries(h, dict, 8);
                out.push_str(&format!("      （il2cpp.h 布局）{} 条\n", canon.len()));
                for (k, v) in &canon {
                    out.push_str(&format!("      [canon {k}] {}\n", dump_runtime_player(h, *v as usize)));
                }
                let rows = dict_entries(h, dict, 8);
                if rows.is_empty() && dict != 0 {
                    out.push_str(&format!("      （字典没读出条目）{}\n", dict_raw(h, dict)));
                }
                for (k, v) in rows {
                    out.push_str(&format!("      [{k}] {}\n", dump_runtime_player(h, v as usize)));
                }
            }
            "roundEnemyData" => {
                let n = w::rd_u64(h, data + 0x10)
                    .map(|l| list_items(h, l, 999).len())
                    .unwrap_or(0);
                out.push_str(&format!("      排期行数={n}\n"));
            }
            "bossRoundInfo" => out.push_str(&format!(
                "      isHiddenBoss={} bossId={:?} hp={}\n",
                w::rd_i32(h, data + 0x10).unwrap_or(0) != 0,
                read_str(h, w::rd_u64(h, data + 0x18).unwrap_or(0)),
                w::rd_i32(h, data + 0x20).unwrap_or(-1)
            )),
            _ => {}
        }
    }
}

/// 准备阶段探针（**必须提权**）。只读；返回一段可读的报告。
#[cfg(target_os = "windows")]
pub fn probe_scene(poll_secs: u64) -> String {
    use std::collections::{HashMap, HashSet};

    let mut out = String::new();
    out.push_str(&format!("elevated={}\n", elevated()));
    let Some(pid) = w::find_pid(GAME_EXE) else {
        out.push_str("没找到 Arknights.exe\n");
        return out;
    };
    let Some(proc) = w::open(pid) else {
        out.push_str(&format!("OpenProcess 失败（pid={pid}）—— 要提权跑\n"));
        return out;
    };
    let h = proc.handle;
    out.push_str(&format!("pid={pid}\n"));

    let regions = w::regions(h);
    let heap_mb: f64 = regions.iter().map(|(_, s)| *s as f64).sum::<f64>() / 1e6;
    out.push_str(&format!("堆：{} 段 / {heap_mb:.0} MB\n", regions.len()));

    let needles: Vec<Vec<u8>> = SCENE_NEEDLES.iter().map(|s| utf16le_needle(s)).collect();
    // 等一会儿：准备阶段的对象是**进对局那一刻**才建出来的，用户点「开始」与探针启动之间
    // 很难卡准，所以重试几轮（每轮 ~7 s，间隔 1.5 s），找到就停。
    let attempts = ((poll_secs.max(1) / 6) as usize + 1).min(12);
    let mut found: Vec<(String, usize)> = Vec::new();
    let mut top: Vec<(String, usize)> = Vec::new();
    for attempt in 0..attempts {
        let t0 = Instant::now();
        found.clear();
        let mut strings: Vec<u64> =
            for_each_chunk(h, &regions, |hh, part| prefix_strings_in(hh, part, &needles));
        strings.sort_unstable();
        strings.dedup();
        if strings.is_empty() {
            out.push_str(&format!(
                "[尝试 {attempt}] 字符串一个都没有（{} ms）\n",
                t0.elapsed().as_millis()
            ));
            std::thread::sleep(Duration::from_millis(1500));
            continue;
        }
        let set: HashSet<u64> = strings.iter().copied().collect();
        let (lo, hi) = (*set.iter().min().unwrap(), *set.iter().max().unwrap());
        let hits = for_each_chunk(h, &regions, |hh, part| hits_in(hh, part, &set, lo, hi));

        // 槽 - 字段偏移 = 对象首址；只看类名是我们关心的那些（顺手统计全部类名，失败时看在哪一屏）
        let mut classes: HashMap<u64, Option<String>> = HashMap::new();
        let mut counts: HashMap<String, usize> = HashMap::new();
        for &p in hits.iter().take(400_000) {
            for off in [0x10usize, 0x18, 0x20, 0x28, 0x30, 0x38] {
                let Some(obj) = p.checked_sub(off) else { continue };
                let Some(cls) = w::rd_u64(h, obj) else { continue };
                let name = classes.entry(cls).or_insert_with(|| w::class_name(h, cls));
                if let Some(n) = name {
                    *counts.entry(n.clone()).or_default() += 1;
                    if SCENE_TARGETS.contains(&n.as_str()) {
                        found.push((n.clone(), obj));
                    }
                }
            }
        }
        top = {
            let mut v: Vec<(String, usize)> = counts.into_iter().collect();
            v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            v.into_iter().take(20).collect()
        };
        out.push_str(&format!(
            "[尝试 {attempt}] 字符串 {} · 槽 {} · 目标对象 {} · {} ms\n",
            strings.len(),
            hits.len(),
            found.len(),
            t0.elapsed().as_millis()
        ));
        if !found.is_empty() {
            // 只找到玩家 / 状态对象还不够：要**有值的那份**（`SceneGameData` 或服务对象），
            // 否则再等一轮 —— 进对局是分批建对象的（2026-11-24 实测：先出现玩家，后出现场景数据）
            let useful = found.iter().any(|(n, _)| {
                n == "SceneGameData"
                    || n == "AutoChessServiceBattleInfo"
                    || n == "AutoChessBattlePreparationStatus"
            });
            if useful {
                break;
            }
            out.push_str("   （只看到玩家 / 状态对象，继续等场景数据…）\n");
        }
        if attempt + 1 < attempts {
            std::thread::sleep(Duration::from_millis(1500));
        }
    }
    if found.is_empty() {
        out.push_str("还是没认出目标对象。下面是从「指向字符串的槽」反推出的类名 top20（用来看现在在哪一屏）：\n");
        for (name, n) in top {
            out.push_str(&format!("   {name:<44} {n}\n"));
        }
        return out;
    }
    found.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
    found.dedup();
    out.push_str(&format!("认出 {} 个目标对象\n", found.len()));

    let mut service: Vec<usize> = Vec::new();
    for (name, va) in &found {
        match name.as_str() {
            "AutoChessServiceBattleInfo" => {
                let started = w::rd_i32(h, va + 0x10).unwrap_or(-1) & 0xff;
                let sd = w::rd_u64(h, va + 0x30).unwrap_or(0);
                out.push_str(&format!(
                    "\n== AutoChessServiceBattleInfo @0x{va:X}\n   started={started} stageId={:?} sceneId={:?} modeId={:?} battleSceneData=0x{sd:X}\n",
                    read_str(h, w::rd_u64(h, va + 0x18).unwrap_or(0)),
                    read_str(h, w::rd_u64(h, va + 0x20).unwrap_or(0)),
                    read_str(h, w::rd_u64(h, va + 0x28).unwrap_or(0)),
                ));
                if sd != 0 {
                    service.push(sd as usize);
                }
            }
            "SceneGameData" => out.push_str(&format!(
                "\n== SceneGameData @0x{va:X}\n   {}\n",
                dump_scene_game_data(h, *va)
            )),
            "StaticScenePlayerData" => out.push_str(&format!(
                "\n== StaticScenePlayerData @0x{va:X}\n   {}\n",
                dump_static_player(h, *va)
            )),
            "RunTimeScenePlayerData" => out.push_str(&format!(
                "\n== RunTimeScenePlayerData @0x{va:X}\n   {}\n   {}\n",
                dump_runtime_player(h, *va),
                dump_board(h, *va)
            )),
            "SceneStateData" => out.push_str(&format!(
                "\n== SceneStateData @0x{va:X}\n   {}\n",
                dump_scene_state(h, *va)
            )),
            other => out.push_str(&format!("\n== {other} @0x{va:X}（只认地址，不做解释）\n")),
        }
    }

    // 总是从每个 `SceneGameData` 往上爬两级（`AutoChessSceneGameData.data@0x18` →
    // `AutoChessBattleSceneData.sceneGameData@0x10`）：2026-11-24 实测准备阶段
    // `AutoChessServiceBattleInfo.battleSceneData` 指向的那份是**空的**（各 module 都没填），
    // 而真正有值的那份 `AutoChessBattleSceneData` 在别处 —— 只有爬上去才找得到。
    let up = |addr: u64| -> Vec<usize> {
        let set: HashSet<u64> = [addr].into_iter().collect();
        for_each_chunk(h, &regions, |hh, part| hits_in(hh, part, &set, addr, addr))
    };
    for (name, va) in &found {
        if name != "SceneGameData" {
            continue;
        }
        for slot in up(*va as u64).into_iter().take(64) {
            let Some(module) = slot.checked_sub(0x18) else { continue };
            if w::class_name(h, w::rd_u64(h, module).unwrap_or(0)).as_deref()
                != Some("AutoChessSceneGameData")
            {
                continue;
            }
            out.push_str(&format!("（往上爬）AutoChessSceneGameData @0x{module:X}\n"));
            for slot2 in up(module as u64).into_iter().take(64) {
                let Some(sd) = slot2.checked_sub(0x10) else { continue };
                if w::class_name(h, w::rd_u64(h, sd).unwrap_or(0)).as_deref()
                    == Some("AutoChessBattleSceneData")
                {
                    out.push_str(&format!("（往上爬）AutoChessBattleSceneData @0x{sd:X}\n"));
                    service.push(sd);
                }
            }
        }
    }

    out.push_str(&format!(
        "\n==== 生产路径（爬升 → 布阵字典）====\n{}\n",
        probe_production_path(h, &regions, &found)
    ));

    // ---- 记录板 / 自战（ADR-0047 / 0048）：走**正式那套**「形状初筛 + 类名收口」 ----
    // 锚点用任意一个已认出的对象的类指针（只要落在同一片元数据里）
    if let Some((_, anchor_va)) = found.first() {
        if let Some(anchor) = w::rd_u64(h, *anchor_va) {
            let lo = anchor.saturating_sub(0x2000_0000);
            let hi = anchor.saturating_add(0x2000_0000);
            let t0 = Instant::now();
            let (runtime_c, self_c) = record_candidates(h, &regions, lo, hi);
            out.push_str(&format!(
                "\n==== 记录板 / 自战对象（扫 {} ms）====\n",
                t0.elapsed().as_millis()
            ));
            let picked = pick_runtime_players(h, runtime_c.clone());
            out.push_str(&format!(
                "玩家运行时：候选 {} / 认出 {} 个\n",
                runtime_c.len(),
                picked.len()
            ));
            for (va, _) in &picked {
                out.push_str(&format!("  玩家运行时 @0x{va:X}\n"));
                out.push_str(&format!("    {}\n", dump_board(h, *va)));
            }
            dump_class_census(h, &runtime_c, "玩家运行时", &mut out);
            dump_class_census(h, &self_c, "自战回合状态", &mut out);
            // 先拿「已认出的对象」反查真正的类指针：`static_players` 里那 4 份是按 band_ 槽找到的，
            // 它们首字才是运行时用的 `Il2CppClass*`（类名反推的那一个未必是同一份 TypeInfo）
            let mut static_cls: u64 = 0;
            for (name, va) in found.iter().filter(|(n, _)| n == "StaticScenePlayerData").take(1) {
                let obj = *va as usize;
                let cls = w::rd_u64(h, obj).unwrap_or(0);
                static_cls = cls;
                out.push_str(&format!(
                    "\n   已知 {name} @0x{obj:X} → 首字(类指针)=0x{cls:X} 类名={:?}\n",
                    w::class_name(h, cls)
                ));
            }
            if static_cls != 0 {
                let inst = instances_of_class(h, &regions, static_cls, 16);
                out.push_str(&format!("   用它枚举实例：{} 个\n", inst.len()));
                for va in inst.iter().take(4) {
                    let band = w::rd_u64(h, *va + 0x20).and_then(|s| read_str(h, s));
                    out.push_str(&format!("      @0x{va:X} bandId={band:?}\n"));
                }
            }

            // 硬路：类名串 → TypeInfo → 「首字 == cls」的实例（不依赖任何形状假设）
            for (name, label) in [
                ("RunTimeScenePlayerData", "RunTimeScenePlayerData"),
                ("StaticScenePlayerData", "StaticScenePlayerData"),
                ("SelfBattleRoundStatus", "SelfBattleRoundStatus"),
                ("AutoChessBattleStatusDataModel", "AutoChessBattleStatusDataModel"),
                ("HelpBattleRoundStatus", "HelpBattleRoundStatus"),
                ("BossBattleRoundStatus", "BossBattleRoundStatus"),
                ("SelfBattleData", "SelfBattleData"),
            ] {
                let t1 = Instant::now();
                let classes = class_from_name(h, &regions, name);
                let mut total = 0usize;
                out.push_str(&format!(
                    "\n   类名 {label}：TypeInfo {} 个（{} ms）\n",
                    classes.len(),
                    t1.elapsed().as_millis()
                ));
                for cls in classes.iter().take(4) {
                    let inst = instances_of_class(h, &regions, *cls, 8);
                    total += inst.len();
                    out.push_str(&format!("      cls=0x{cls:X} → 实例 {}\n", inst.len()));
                    for va in inst.iter().take(4) {
                        let mut words = String::new();
                        for off in (0x10..=0x40).step_by(8) {
                            words.push_str(&format!(" +{off:#x}=0x{:X}", w::rd_u64(h, va + off).unwrap_or(0)));
                        }
                        out.push_str(&format!("        @0x{va:X}{words}\n"));
                        for off in (0x10..=0x30).step_by(4) {
                            if let Some(v) = w::rd_i32(h, va + off) {
                                out.push_str(&format!("           +{off:#x}(i32)={v}\n"));
                            }
                        }
                    }
                }
                out.push_str(&format!("      合计实例 {total}\n"));
            }

            // 状态模型：`AutoChessBattleStatusDataModel` 有实例，顺着它的字段找自战状态
            {
                let t1 = Instant::now();
                let classes = class_from_name(h, &regions, "AutoChessBattleStatusDataModel");
                let mut total = 0usize;
                for cls in classes.iter().take(4) {
                    let inst = instances_of_class(h, &regions, *cls, 8);
                    total += inst.len();
                    for va in inst.iter().take(8) {
                        let mut line = format!("      模型 @0x{va:X}");
                        for (off, what) in [
                            (0x28usize, "roundStatus"),
                            (0x30, "self"),
                            (0x38, "help"),
                            (0x40, "boss"),
                        ] {
                            let p = w::rd_u64(h, va + off).unwrap_or(0);
                            line.push_str(&format!("  {what}=0x{p:X}"));
                            if (0x1_0000..0x8000_0000_0000).contains(&p) {
                                let name = w::rd_u64(h, p as usize)
                                    .and_then(|c| w::class_name(h, c))
                                    .unwrap_or_default();
                                line.push_str(&format!("({name})"));
                                let ints: Vec<i32> = [0x10usize, 0x14, 0x18, 0x30, 0x34]
                                    .iter()
                                    .map(|o| w::rd_i32(h, p as usize + o).unwrap_or(-1))
                                    .collect();
                                line.push_str(&format!(" ints{ints:?}"));
                            }
                        }
                        out.push_str(&line);
                        out.push_str("\n");
                    }
                }
                out.push_str(&format!(
                    "    状态模型实例合计 {total}（{} ms）\n",
                    t1.elapsed().as_millis()
                ));
            }

            // 旧的兜底：拿「所有看起来像类指针的词」当类名问（噪声大，仅作对照）
            for (needle, label) in [
                ("RunTimeScenePlayerData", "RunTimeScenePlayerData"),
                ("SelfBattleRoundStatus", "SelfBattleRoundStatus"),
                ("StaticScenePlayerData", "StaticScenePlayerData"),
            ] {
                let t1 = Instant::now();
                let (inst, classes) =
                    find_instances_by_class(h, &regions, lo, hi, needle, 16);
                out.push_str(&format!(
                    "   按类名找 {label}：类 {} 个 → 实例 {} 个（{} ms）\n",
                    classes,
                    inst.len(),
                    t1.elapsed().as_millis()
                ));
                for (va, _) in inst.iter().take(4) {
                    match label {
                        "RunTimeScenePlayerData" => {
                            out.push_str(&format!("      @0x{va:X} {}\n", dump_board(h, *va)));
                        }
                        "SelfBattleRoundStatus" => {
                            let total = w::rd_i32(h, *va + 0x10).unwrap_or(-1);
                            let killed = w::rd_i32(h, *va + 0x30).unwrap_or(-1);
                            let escaped = w::rd_i32(h, *va + 0x34).unwrap_or(-1);
                            out.push_str(&format!(
                                "      @0x{va:X} 应出={total} 已杀={killed} 已漏={escaped}\n"
                            ));
                        }
                        _ => {
                            out.push_str(&format!("      @0x{va:X} {}\n", dump_static_player(h, *va)));
                        }
                    }
                }
            }
            let self_pick = pick_self_battle(h, self_c.clone());
            out.push_str(&format!(
                "自战回合状态：候选 {} / 认出 {:?}\n",
                self_c.len(),
                self_pick.map(|(va, _)| va)
            ));
            if let Some((va, _)) = self_pick {
                if let Some((total, killed, escaped)) = read_self(h, va) {
                    out.push_str(&format!("   应出={total} 已杀={killed} 已漏={escaped}\n"));
                }
            }
        }
    }

    service.sort_unstable();
    service.dedup();
    for sd in service.iter().take(4) {
        let mode = w::rd_u64(h, *sd + 0x10)
            .map(|m| m as usize)
            .and_then(|m| w::rd_u64(h, m + 0x18))
            .map(|d| d as usize)
            .and_then(|d| w::rd_u64(h, d + 0x10))
            .and_then(|s| read_str(h, s));
        out.push_str(&format!(
            "\n---- AutoChessBattleSceneData @0x{sd:X}（sceneGameData.modeId={mode:?}）的 12 个 module ----\n"
        ));
        dump_scene_data(h, *sd, &mut out);
    }

    // 连读挑「有值的那份」：sceneGameData.modeId 非空的那个（空壳那份在准备阶段是常态）
    let live_sd = service
        .iter()
        .copied()
        .find(|sd| {
            w::rd_u64(h, sd + 0x10)
                .map(|m| m as usize)
                .and_then(|m| w::rd_u64(h, m + 0x18))
                .map(|d| d as usize)
                .and_then(|d| w::rd_u64(h, d + 0x10))
                .is_some()
        })
        .or_else(|| service.first().copied());
    // 点读几拍：看准备阶段这些值是否在动（阶段 / 回合 / 金币 / 盟约人数）
    if let Some(sd) = live_sd {
        out.push_str("\n---- 连读（每 1 s 一拍，最多 6 拍） ----\n");
        for i in 0..poll_secs.clamp(1, 6) {
            let module = |off: usize| w::rd_u64(h, sd + off).unwrap_or(0) as usize;
            let data_of = |m: usize| {
                if m == 0 {
                    0
                } else {
                    w::rd_u64(h, m + 0x18).unwrap_or(0) as usize
                }
            };
            let state_data = data_of(module(0x28));
            let rt_data = data_of(module(0x30));
            let state = if state_data != 0 {
                dump_scene_state(h, state_data)
            } else {
                "(没有 sceneStateData)".into()
            };
            let players = if rt_data != 0 {
                let dict = w::rd_u64(h, rt_data + 0x10).unwrap_or(0) as usize;
                dict_entries(h, dict, 8)
                    .into_iter()
                    .map(|(k, v)| format!("[{k}] {}", dump_runtime_player(h, v as usize)))
                    .collect::<Vec<_>>()
                    .join(" | ")
            } else {
                "(没有 playerRunTimeData)".into()
            };
            out.push_str(&format!("[{i}] {state} :: {players}\n"));
            std::thread::sleep(Duration::from_millis(1000));
        }
    }
    out
}

#[cfg(not(target_os = "windows"))]
pub fn probe_scene(_poll_secs: u64) -> String {
    "这个平台读不了游戏内存\n".into()
}

fn render(table: &BTreeMap<u32, Vec<LiveRound>>) -> String {
    let mut out = String::new();
    for (round, items) in table {
        out.push_str(&format!("== 第 {round} 回合 ==\n"));
        let mut agg: BTreeMap<(&str, i32), i32> = BTreeMap::new();
        for it in items {
            *agg.entry((it.key.as_str(), it.kind)).or_default() += it.count;
        }
        for ((key, kind), total) in agg {
            out.push_str(&format!("   {key:<26} type={kind:<2} 合计 {total}\n"));
        }
    }
    out
}


#[cfg(test)]
mod worker_finish_tests {
    use super::{finish_worker, DoneKind, LiveSession, Snapshot};

    fn snap(saved: Option<&str>) -> Snapshot {
        Snapshot {
            phase: "live".into(),
            running: true,
            ended_seq: 7,
            session: Some(LiveSession {
                started_at: 1,
                ended_at: 2,
                phase: "结算".into(),
                saved: saved.map(str::to_string),
                seed: 42,
            }),
            ..Default::default()
        }
    }

    /// 正常结算的备注仍要带落盘路径，且 `ended_seq` 只加一次（ADR-0213）。
    #[test]
    fn 正常结算备注带落盘路径且只加一次序号() {
        let out = finish_worker(snap(Some("matches/a.json")), DoneKind::Settled);
        assert_eq!(out.phase, "done");
        assert!(!out.running);
        assert_eq!(out.ended_seq, 8);
        assert!(out.session.is_some(), "收尾保留 session");
        assert!(out
            .note
            .as_deref()
            .unwrap_or_default()
            .contains("matches/a.json"));
    }

    /// 中途退出 / 扫到已落盘局各有自己的备注，不会被通用结算文案盖掉（ADR-0213）。
    #[test]
    fn 中途退出与已落盘备注不会被通用结算盖掉() {
        let out = finish_worker(snap(None), DoneKind::Abandoned);
        assert!(out
            .note
            .as_deref()
            .unwrap_or_default()
            .contains("中途退出"));
        assert_eq!(out.ended_seq, 8);

        let out = finish_worker(snap(None), DoneKind::AlreadySaved { scanned_ms: 321 });
        assert!(out
            .note
            .as_deref()
            .unwrap_or_default()
            .contains("已经结算并落盘"));
        assert_eq!(out.scanned_ms, 321);
        assert_eq!(out.ended_seq, 8);
        assert!(out.session.is_some());
    }
}

#[cfg(test)]
mod char_output_merge_tests {
    use super::{char_code, merge_by_type, token_owner_code};

    /// 召唤物键里带召唤者代号（`token_<数字>_<代号>_*`），道具 / 装置没有（ADR-0203）。
    #[test]
    fn 召唤物键按代号认领干员() {
        assert_eq!(token_owner_code("token_10009_weedy_cannon"), Some("weedy"));
        assert_eq!(token_owner_code("token_10037_mitm_trshrb"), Some("mitm"));
        assert_eq!(token_owner_code("token_10020_mons3tr"), Some("mons3tr"));
        // 装备 / 装置：认不出归属，交给前端标「道具」
        assert_eq!(token_owner_code("trap_1132_acarm132"), None);
        // 干员键不是召唤物
        assert_eq!(token_owner_code("char_400_weedy"), None);
        assert_eq!(char_code("char_400_weedy"), "weedy");
        assert_eq!(char_code("char_1027_greyy2"), "greyy2");
    }

    /// 召唤物的分桶并进干员行：短了就补 0，源为空不动。
    #[test]
    fn 召唤物的分桶并进干员行() {
        let mut dst = vec![0.0, 100.0, 50.0];
        merge_by_type(&mut dst, &[0.0, 30.0, 0.0, 7.0, 0.0, 0.0]);
        assert_eq!(dst.len(), 6, "长度不够就补 0");
        assert_eq!(dst[1], 130.0);
        assert_eq!(dst[3], 7.0);
        merge_by_type(&mut dst, &[]);
        assert_eq!(dst.len(), 6, "源是空的就别动");
    }
}

#[cfg(test)]
mod stale_status_tests {
    use super::{stale_status_at, STATUS_STALE_SECS};

    const NOW: i64 = 1_800_000_000;

    /// 还在打（备战 / 作战 / 等开战）而截止时刻停在 5 分钟以前 = 旧对象，缓存要重扫
    #[test]
    fn 对局中过了五分钟就判旧() {
        assert!(stale_status_at(3, NOW - STATUS_STALE_SECS - 1, NOW));
        assert!(stale_status_at(5, NOW - 3600, NOW));
        assert!(stale_status_at(100, NOW - 3600, NOW)); // 等开战
        assert!(stale_status_at(104, NOW - 3600, NOW)); // 首领战重开
    }

    /// 刚好 5 分钟、还差 1 秒：都不算旧（判据是「超过」，不是「达到」）
    #[test]
    fn 五秒内不算旧() {
        assert!(!stale_status_at(3, NOW - STATUS_STALE_SECS, NOW));
        assert!(!stale_status_at(3, NOW - STATUS_STALE_SECS + 1, NOW));
    }

    /// 结算 / 结束 / 暂停：`force_end` 停多久都不算旧 —— 那几拍本来就不再有下一拍
    #[test]
    fn 结算结束暂停一律不算旧() {
        for state in [7, 8, 9] {
            assert!(!stale_status_at(state, NOW - 86_400, NOW));
        }
    }

    /// 没有截止时刻（0 / 负数）：不拿它判旧，交给别的判据
    #[test]
    fn 没有截止时刻不算旧() {
        assert!(!stale_status_at(3, 0, NOW));
        assert!(!stale_status_at(3, -1, NOW));
    }
}

#[cfg(test)]
mod service_chain_tests {
    use std::collections::BTreeMap;

    use crate::memread::MemSource;

    use super::{status_from_service_chain_in, ALLSTATE_STATUS_OFF, PROTO_STATUS_OFF};

    const NOW: i64 = 1_800_000_000;
    const SVC_CLASS: u64 = 0x10_0000;
    const SERVICE_BASE: u64 = 0x10_0100;
    const CORE_BASE: u64 = 0x10_0200;
    const PROTO_CLASS: u64 = 0x10_0300;
    const ALL_CLASS: u64 = 0x10_0400;
    const STATUS_CLASS: u64 = 0x10_0500;
    const STATIC_FIELDS: usize = 0x11_0000;
    const SERVICE: usize = 0x20_0000;
    const MODE: usize = 0x20_0200;
    const SERVER: usize = 0x20_0400;
    const PROCESSOR: usize = 0x20_0600;
    const SUITE: usize = 0x20_0800;
    const LIST: usize = 0x20_0A00;
    const ITEMS: usize = 0x20_0C00;
    const PROTO: usize = 0x20_1000;
    const ALLSTATE: usize = 0x20_1200;
    const STATUS: usize = 0x20_1400;
    const PLAYERS_LIST: usize = 0x20_1600;
    const ENEMIES_LIST: usize = 0x20_1700;

    struct FakeMem {
        bytes: BTreeMap<usize, u8>,
        strings: BTreeMap<u64, String>,
    }

    impl FakeMem {
        fn put_u64(&mut self, addr: usize, v: u64) {
            for (i, b) in v.to_le_bytes().iter().enumerate() {
                self.bytes.insert(addr + i, *b);
            }
        }
        fn put_i32(&mut self, addr: usize, v: i32) {
            for (i, b) in v.to_le_bytes().iter().enumerate() {
                self.bytes.insert(addr + i, *b);
            }
        }
        fn put_string(&mut self, addr: u64, s: &str) {
            // 类名 / 命名空间是 C 字符串（裸字节 + NUL），不是 il2cpp String 对象。
            for (i, b) in s.as_bytes().iter().enumerate() {
                self.bytes.insert(addr as usize + i, *b);
            }
            self.bytes.insert(addr as usize + s.len(), 0);
        }
    }

    impl MemSource for FakeMem {
        fn read(&self, addr: usize, buf: &mut [u8]) -> Option<usize> {
            let mut got = 0;
            while got < buf.len() {
                match self.bytes.get(&(addr + got)) {
                    Some(b) => {
                        buf[got] = *b;
                        got += 1;
                    }
                    None => break,
                }
            }
            if got == 0 {
                None
            } else {
                Some(got)
            }
        }
        fn string(&self, va: u64) -> Option<String> {
            self.strings.get(&va).cloned()
        }
    }

    fn class_struct(m: &mut FakeMem, cls: u64, name: &str, name_va: u64) {
        m.put_u64(cls as usize + 0x10, name_va);
        m.put_string(name_va, name);
    }

    /// 搭一份对局中的最小对象图：类 → 父类 → 父类 → 静态 s_instance → … → status。
    fn fixture() -> FakeMem {
        let mut m = FakeMem {
            bytes: BTreeMap::new(),
            strings: BTreeMap::new(),
        };
        class_struct(&mut m, SVC_CLASS, "AutoChessService", 0x30_0000);
        class_struct(&mut m, PROTO_CLASS, "AutoChessBattleSceneChangeStatusDn", 0x30_0100);
        class_struct(&mut m, ALL_CLASS, "AutoChessBattleSceneAllStateSyncDn", 0x30_0200);
        class_struct(&mut m, STATUS_CLASS, "AutoChessBattleSceneStatus", 0x30_0300);
        m.put_u64(SVC_CLASS as usize + 0x58, SERVICE_BASE);
        m.put_u64(SERVICE_BASE as usize + 0x58, CORE_BASE);
        m.put_u64(CORE_BASE as usize + 0xB8, STATIC_FIELDS as u64);
        m.put_u64(STATIC_FIELDS, SERVICE as u64);
        m.put_u64(SERVICE, SVC_CLASS);
        m.put_u64(SERVICE + 0x28, MODE as u64);
        m.put_u64(MODE + 0x28, SERVER as u64);
        m.put_u64(SERVER + 0x38, PROCESSOR as u64);
        m.put_u64(PROCESSOR + 0x18, SUITE as u64);
        m.put_u64(SUITE + 0x18, LIST as u64);
        m.put_u64(LIST + 0x10, ITEMS as u64);
        m.put_i32(LIST + 0x18, 2);
        m.put_u64(ITEMS + 0x20, PROTO as u64);
        m.put_u64(ITEMS + 0x28, ALLSTATE as u64);
        m.put_u64(PROTO, PROTO_CLASS);
        m.put_u64(PROTO + PROTO_STATUS_OFF, STATUS as u64);
        m.put_u64(ALLSTATE, ALL_CLASS);
        m.put_u64(ALLSTATE + ALLSTATE_STATUS_OFF, 0);
        m.put_u64(STATUS, STATUS_CLASS);
        m.put_i32(STATUS + 0x14, 3);
        m.put_i32(STATUS + 0x18, 5);
        m.put_u64(STATUS + 0x20, (NOW + 60) as u64);
        m.put_u64(STATUS + 0x28, PLAYERS_LIST as u64);
        m.put_u64(STATUS + 0x30, ENEMIES_LIST as u64);
        for lp in [PLAYERS_LIST, ENEMIES_LIST] {
            m.put_u64(lp + 0x10, ITEMS as u64);
            m.put_i32(lp + 0x18, 0);
        }
        m
    }

    fn run(
        m: &FakeMem,
        proto_class: u64,
        allstate_class: u64,
        match_start: i64,
    ) -> Option<(usize, u64)> {
        status_from_service_chain_in(m, SVC_CLASS, proto_class, allstate_class, NOW, match_start)
    }

    #[test]
    fn 静态链能点到当前状态对象() {
        let m = fixture();
        assert_eq!(
            run(&m, PROTO_CLASS, ALL_CLASS, NOW - 1000),
            Some((STATUS, STATUS_CLASS))
        );
        // 类指针还不知道（旧缓存 / 首次）：按协议类名也能找到
        assert_eq!(
            run(&m, 0, 0, NOW - 1000),
            Some((STATUS, STATUS_CLASS))
        );
    }

    #[test]
    fn 非对局或断链时返回空() {
        let mut m = fixture();
        m.put_u64(STATIC_FIELDS, 0);
        assert_eq!(run(&m, PROTO_CLASS, ALL_CLASS, NOW - 1000), None);
    }

    #[test]
    fn 初始份也能兜底且要过新鲜度闸门() {
        let mut m = fixture();
        m.put_u64(PROTO + PROTO_STATUS_OFF, 0); // 302 的当前份还没到
        m.put_u64(ALLSTATE + ALLSTATE_STATUS_OFF, STATUS as u64);
        assert_eq!(
            run(&m, PROTO_CLASS, ALL_CLASS, NOW - 1000),
            Some((STATUS, STATUS_CLASS))
        );
        // 过期（state=3，截止时刻停在 5 分钟前）→ 不采用
        let mut old = fixture();
        old.put_u64(STATUS + 0x20, (NOW - 3600) as u64);
        assert_eq!(run(&old, PROTO_CLASS, ALL_CLASS, NOW - 1000), None);
        // 上一局的对象（截止时刻早于本局开赛）→ 不采用
        let m = fixture();
        assert_eq!(run(&m, PROTO_CLASS, ALL_CLASS, NOW + 3600), None);
    }
}

#[cfg(test)]
mod build_gate_tests {
    use super::{contract, judge_fingerprint, pick_candidate};

    const EXP: (u64, u64) = (47_084_612, 225_162_728);

    /// 两个指纹都一模一样才算对上
    #[test]
    fn 两个指纹都一致才算对上() {
        assert_eq!(judge_fingerprint(EXP, (Some(EXP.0), Some(EXP.1))), "ok");
    }

    /// 任一指纹不同 = 明确不匹配（不拿「差不多」放行）
    #[test]
    fn 任一指纹不同就是不一致() {
        assert_eq!(judge_fingerprint(EXP, (Some(EXP.0 + 1), Some(EXP.1))), "mismatch");
        assert_eq!(judge_fingerprint(EXP, (Some(EXP.0), Some(EXP.1 - 1))), "mismatch");
        assert_eq!(judge_fingerprint(EXP, (Some(0), Some(0))), "mismatch");
    }

    /// 读不到文件就不判（`unknown`）：未知不等于不一致，不能凭猜拦人
    #[test]
    fn 读不到指纹就不判() {
        assert_eq!(judge_fingerprint(EXP, (None, Some(EXP.1))), "unknown");
        assert_eq!(judge_fingerprint(EXP, (Some(EXP.0), None)), "unknown");
        assert_eq!(judge_fingerprint(EXP, (None, None)), "unknown");
    }

    /// 多个同名进程（本体 + 启动器）：启动器目录先出现、本体在后 —— 对上的那份说了算
    #[test]
    fn 多份候选里对上的那份说了算() {
        let launcher = (Some(1_234u64), Some(5_678u64));
        let real = (Some(EXP.0), Some(EXP.1));
        assert_eq!(pick_candidate(EXP, &[launcher, real]), real);
        assert_eq!(pick_candidate(EXP, &[real, launcher]), real);
    }

    /// 都没对上：报第一份**完整**的（读数比半份有用），别退回「读不到」
    #[test]
    fn 都没对上时报第一份完整的() {
        let half = (None, Some(5_678u64));
        let other = (Some(1_234u64), Some(5_678u64));
        assert_eq!(pick_candidate(EXP, &[half, other]), other);
        // 全是半份：退回第一份，交给 judge 判 unknown
        assert_eq!(pick_candidate(EXP, &[half]), half);
    }

    /// 入库的契约必须能被解析出「版本 + 两个指纹」——解析失败的后果是闸门静默失效，
    /// 那正好是这条 ADR 要防的情况。
    #[test]
    fn 契约里的构建指纹读得出来() {
        let c = contract().expect("scripts/il2cpp_contract.json 的 build 段没解析出来");
        assert!(c.client_version.split('.').count() >= 2, "clientVersion 形如 2.8.01：{}", c.client_version);
        assert!(c.metadata_bytes > 1_000_000, "metadataBytes 太小：{}", c.metadata_bytes);
        assert!(c.game_assembly_bytes > 1_000_000, "gameAssemblyBytes 太小：{}", c.game_assembly_bytes);
    }
}

#[cfg(test)]
mod season_gate_tests {
    use super::{contract, judge_season, season_check_of};

    fn acts(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    /// 同季：所有对局帧都是契约那一季
    #[test]
    fn 同季就算对得上() {
        assert_eq!(judge_season("act3autochess", &acts(&["act3autochess"])), "ok");
        assert_eq!(
            judge_season("act3autochess", &acts(&["act3autochess", "act3autochess"])),
            "ok"
        );
    }

    /// 看到别的赛季 = 明确不一致（这一条才拦错数据）
    #[test]
    fn 看到别的赛季就不一致() {
        assert_eq!(judge_season("act3autochess", &acts(&["act4autochess"])), "mismatch");
        // 老赛季的对局也算不一致：数据包里只有一季的表
        assert_eq!(judge_season("act3autochess", &acts(&["act2autochess"])), "mismatch");
        // 混着也不放行
        assert_eq!(
            judge_season("act3autochess", &acts(&["act3autochess", "act4autochess"])),
            "mismatch"
        );
    }

    /// 还没看到对局帧就不下结论（不能把「还没开局」当换季，每次启动都假报一条）
    #[test]
    fn 没看到对局帧就不判() {
        assert_eq!(judge_season("act3autochess", &[]), "unknown");
    }

    /// 契约里没有赛季 id（老契约 / 解析失败）：不判，不猜
    #[test]
    fn 契约没有赛季就不判() {
        assert_eq!(judge_season("", &acts(&["act4autochess"])), "unknown");
    }

    /// 入库的契约必须带赛季 id：缺了这一格，闸门等于不存在（正好是这条 ADR 要防的）
    #[test]
    fn 契约里的赛季读得出来() {
        let c = contract().expect("scripts/il2cpp_contract.json 的 build 段没解析出来");
        let act = c.act_id.as_deref().unwrap_or_default();
        assert_eq!(act, "act3autochess", "契约里的 actId 应当是本季那一季：{act}");
        assert!(!c.data_version.as_deref().unwrap_or_default().is_empty(), "契约里没有 dataVersion");
    }

    /// 对外形状：不一致时两边都要写清（自检那一行与 `app.log` 共用这一句）
    #[test]
    fn 不一致时两边都写出来() {
        let c = season_check_of("act3autochess", "26-11-27", &acts(&["act4autochess"]));
        assert_eq!(c.state, "mismatch");
        assert_eq!(c.expected_act, "act3autochess");
        assert_eq!(c.data_version, "26-11-27");
        assert_eq!(c.observed_acts, acts(&["act4autochess"]));
        assert!(c.detail.contains("act3autochess"), "{}", c.detail);
        assert!(c.detail.contains("act4autochess"), "{}", c.detail);
    }

    /// 还没对局：结论写「未校验」，别让用户以为坏了
    #[test]
    fn 还没对局时写未校验() {
        let c = season_check_of("act3autochess", "26-11-27", &[]);
        assert_eq!(c.state, "unknown");
        assert!(c.detail.contains("还没看到"), "{}", c.detail);
    }
}

#[cfg(test)]
mod match_watermark_tests {
    use super::{status_before_match, MATCH_START_GRACE_SECS, NEW_MATCH_SETTLE_GUARD_SECS};

    const START: i64 = 1_800_000_000;

    /// 上一局结算（`state=7 round=15`）的对象放到下一局：截止时刻远早于开赛 = 不是本局的。
    /// `stale_status_at` 对 7/8/9 一律放行，所以必须另有一条时间判据（ADR-0072）。
    #[test]
    fn 上一局的结算对象不算本局() {
        assert!(status_before_match(7, START - 600, START, START));
        assert!(status_before_match(7, START - MATCH_START_GRACE_SECS - 1, START, START));
        // 结算那几拍 `force_end` 可能没写：新局头 5 分钟内出现结算 / 结束，只能是上一局的
        assert!(status_before_match(7, 0, START + 10, START));
        assert!(status_before_match(8, 0, START + 10, START));
    }

    /// 本局自己的对象：截止时刻在未来（阶段还剩几十秒）/ 刚好卡在余量内都放行
    #[test]
    fn 本局的对象放行() {
        assert!(!status_before_match(3, START + 30, START, START));
        assert!(!status_before_match(3, START - MATCH_START_GRACE_SECS, START, START));
        // 没有截止时刻的「备战 / 作战」照常放行（第一拍还没写出来）
        assert!(!status_before_match(3, 0, START + 10, START));
    }

    /// 5 分钟之后本局真的可以结算了：`force_end` 没写也不再按「上一局」挡
    #[test]
    fn 新局五分钟后不再挡结算() {
        assert!(!status_before_match(7, 0, START + NEW_MATCH_SETTLE_GUARD_SECS + 1, START));
    }

    /// 没有水位线（采集端还没写 `scene.json`）：一律放行，不能把「启动时正停在结算屏」挡掉
    #[test]
    fn 没有水位线不挡() {
        assert!(!status_before_match(7, START - 86_400, START, 0));
        assert!(!status_before_match(7, 0, START, 0));
    }
}

#[cfg(test)]
mod band_timeline_tests {
    use super::{band_points_of, RecBandPoint};

    fn s(v: &str) -> Option<String> {
        Some(v.to_string())
    }

    fn pt(round: i32, band: Option<&str>, skill: Option<&str>) -> RecBandPoint {
        RecBandPoint {
            round,
            band: band.map(|v| v.to_string()),
            skill: skill.map(|v| v.to_string()),
        }
    }

    /// 策略整局不变 → 只有一条（R1），不会每回合重复
    #[test]
    fn 策略不变只留一条() {
        let pts = band_points_of((1..=15).map(|r| (r, s("band_amiya"), None)));
        assert_eq!(pts, vec![pt(1, Some("band_amiya"), None)]);
    }

    /// 道具换策略 → R6 多一条，且带上当时读到的当前值
    #[test]
    fn 道具换策略记一个变化点() {
        let mut rows = Vec::new();
        for r in 1..=15 {
            let band = if r < 6 { "band_amiya" } else { "band_sarkazb" };
            rows.push((r, s(band), None));
        }
        let pts = band_points_of(rows);
        assert_eq!(
            pts,
            vec![
                pt(1, Some("band_amiya"), None),
                pt(6, Some("band_sarkazb"), None),
            ]
        );
    }

    /// 追随者们：策略不变、指令每回合换 → 每回合一条（只有指令在变）
    #[test]
    fn 指令每回合换就每回合记一条() {
        let rows: Vec<(i32, Option<String>, Option<String>)> = (1..=15)
            .map(|r| (r, s("band_random"), s(&format!("skill_change_{r}"))))
            .collect();
        let pts = band_points_of(rows);
        assert_eq!(pts.len(), 15);
        assert!(pts.iter().all(|p| p.band.as_deref() == Some("band_random")));
        assert_eq!(pts[0].skill.as_deref(), Some("skill_change_1"));
        assert_eq!(pts[14].round, 15);
    }

    /// 某一拍没读到（None）不算变化：既不产新点，也不把上一次的值写成空
    #[test]
    fn 读空不算变化() {
        let rows: Vec<(i32, Option<String>, Option<String>)> = vec![
            (1, s("band_amiya"), None),
            (2, None, None),
            (3, s("band_amiya"), None),
            (4, None, s("skill_x")),
        ];
        let pts = band_points_of(rows);
        assert_eq!(
            pts,
            vec![
                pt(1, Some("band_amiya"), None),
                pt(4, Some("band_amiya"), Some("skill_x")),
            ]
        );
    }
}

#[cfg(test)]
mod rec_round_tests {
    use super::RecRound;

    /// 每回合的商店等级按 `shopLv` 落盘（前端按这个键读；写错就整块不显示）
    #[test]
    fn 每回合商店等级序列化成_camel_case() {
        let r = RecRound {
            round: 7,
            chess: vec![],
            bonds: vec![],
            shop_lv: 5,
            hp_start: Some(20),
            hp_end: Some(16),
            hp_lost: Some(4),
            battle_secs: Some(167.5),
            game_secs: Some(251.25),
        };
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v["shopLv"], 5);
        // 每回合的生命首末（用户 2026-12-01：「全员掉血的回合明细」）—— 前端按这两个键画 `−4`
        assert_eq!(v["hpStart"], 20);
        assert_eq!(v["hpEnd"], 16);
        // 实际战斗时长（ADR-0160）：前端按 `battleSecs` 画 `2:47`
        assert_eq!(v["battleSecs"], 167.5);
        // 游戏内时长（ADR-0163）：DPS 的分母
        assert_eq!(v["gameSecs"], 251.25);
        assert!(v.get("shop_lv").is_none(), "不许漏出 snake_case");
        assert!(v.get("battle_secs").is_none(), "不许漏出 snake_case");
        assert!(v.get("game_secs").is_none(), "不许漏出 snake_case");
    }

    /// 战斗时长按 **BattleController 地址**分段：换实例 = 新的一段（ADR-0162）。
    /// 离开战斗阶段就封口，下一回合备战里的钟再高也不改写上一回合（ADR-0244）。
    #[cfg(target_os = "windows")]
    #[test]
    fn 回合战斗时长按战斗实例分段() {
        use super::RecBook;
        let mut b = RecBook::default();
        assert!(!b.absorb_phase(14, 3, Some((1, 10.0, None)))); // 备战：不算
        assert!(b.absorb_phase(14, 6, Some((1, 50.0, None)))); // 第一场
        b.absorb_phase(14, 6, Some((1, 120.0, None)));
        assert_eq!(b.battle_secs.get(&14), Some(&120.0));
        // 离开战斗阶段 → 封口；R15 备战里钟涨到 150 不再改写 R14
        assert!(!b.absorb_phase(15, 3, Some((1, 150.0, None))));
        assert_eq!(b.battle_secs.get(&14), Some(&120.0));
        assert!(!b.battle_secs.contains_key(&15));
        // 新一场（地址变了）：从 0 起算，归 R15
        assert!(b.absorb_phase(15, 6, Some((2, 0.4, None))));
        assert_eq!(b.battle_secs.get(&15), Some(&0.4));
        b.absorb_phase(15, 6, Some((2, 42.5, None)));
        assert_eq!(b.battle_secs.get(&15), Some(&42.5));
    }

    /// 同一个 `BattleController` 跨回合复用时：上一场离开战斗阶段就封口；下一回合
    /// 刚进战斗读到的是上一场多活的钟（待定），钟回落后丢掉它、从新值起算（ADR-0163 / 0244）。
    #[cfg(target_os = "windows")]
    #[test]
    fn 同一战斗实例跨回合按钟回落切段() {
        use super::RecBook;
        let mut b = RecBook::default();
        assert!(b.absorb_phase(1, 6, Some((1, 10.0, Some(18.0)))));
        b.absorb_phase(1, 6, Some((1, 50.0, Some(85.0))));
        assert_eq!(b.battle_secs.get(&1), Some(&50.0));
        assert_eq!(b.game_secs.get(&1), Some(&85.0));
        // 第 1 回合战斗结束 → 封口
        assert!(!b.absorb_phase(2, 3, Some((1, 55.0, Some(92.0)))));
        assert_eq!(b.battle_secs.get(&1), Some(&50.0));
        assert_eq!(b.game_secs.get(&1), Some(&85.0));
        // R2 头几拍同一个实例读到的是上一场多活的钟：待定，不回头改 R1
        assert!(b.absorb_phase(2, 6, Some((1, 55.0, Some(92.0)))));
        assert_eq!(b.battle_secs.get(&1), Some(&50.0));
        assert_eq!(b.game_secs.get(&1), Some(&85.0));
        // 新一场从 0 起算：钟回落 → 切到 R2
        assert!(b.absorb_phase(2, 6, Some((1, 0.4, Some(0.6)))));
        assert_eq!(b.battle_secs.get(&2), Some(&0.4));
        assert_eq!(b.game_secs.get(&2), Some(&0.6));
        b.absorb_phase(2, 6, Some((1, 42.0, Some(63.5))));
        assert_eq!(b.battle_secs.get(&2), Some(&42.0));
        assert_eq!(b.game_secs.get(&2), Some(&63.5));
    }

    /// 同一回合里钟回落 = 真正开打（之前是备战）：从复位后的值重新起算，不保留备战值。
    #[cfg(target_os = "windows")]
    #[test]
    fn 同一回合钟回落丢掉备战段() {
        use super::RecBook;
        let mut b = RecBook::default();
        assert!(b.absorb_phase(1, 6, Some((1, 50.0, Some(85.0)))));
        assert_eq!(b.battle_secs.get(&1), Some(&50.0));
        assert_eq!(b.game_secs.get(&1), Some(&85.0));
        assert!(b.absorb_phase(1, 6, Some((1, 0.4, Some(0.6)))));
        assert_eq!(b.battle_secs.get(&1), Some(&0.4));
        assert_eq!(b.game_secs.get(&1), Some(&0.6));
        b.absorb_phase(1, 6, Some((1, 42.0, Some(63.0))));
        assert_eq!(b.battle_secs.get(&1), Some(&42.0));
        assert_eq!(b.game_secs.get(&1), Some(&63.0));
    }

    /// 战斗一离开战斗阶段就封口：备战期间游戏钟照涨，也不能再写进上一回合，更不能把
    /// 上一场的尾巴带进下一回合。2026-12-27 04:30 那局：R14 只打了约 28 s，
    /// R15 备战 3.5 分钟后进入战斗时读到同一把钟的 208.76 s，旧实现把它记进了 R14。
    #[cfg(target_os = "windows")]
    #[test]
    fn 战斗结束后冻结时长_备战钟涨不再记上一回合() {
        use super::RecBook;
        let mut b = RecBook::default();
        // R14 入场：先读到上一场 / 备战带下来的 37.37 s（不算数），回落之后才真正开打
        assert!(b.absorb_phase(14, 6, Some((1, 37.4, Some(37.37)))));
        b.absorb_phase(14, 6, Some((1, 0.23, Some(0.20))));
        b.absorb_phase(14, 6, Some((1, 24.5, Some(45.0))));
        assert_eq!(b.battle_secs.get(&14), Some(&24.5));
        assert_eq!(b.game_secs.get(&14), Some(&45.0));
        // 离开 boss 战 → 立刻封口，最后的 24.5 / 45.0 就是 R14 的终值
        assert!(!b.absorb_phase(15, 3, Some((1, 52.6, Some(92.0)))));
        assert_eq!(b.battle_secs.get(&14), Some(&24.5));
        assert_eq!(b.game_secs.get(&14), Some(&45.0));
        // 备战期间这把钟照涨（实测 game 到 203.6 / real 到 208.76），一拍都不许算
        assert!(!b.absorb_phase(15, 3, Some((1, 200.0, Some(203.6)))));
        assert!(!b.absorb_phase(15, 3, None));
        assert_eq!(b.battle_secs.get(&14), Some(&24.5));
        assert_eq!(b.game_secs.get(&14), Some(&45.0));
        assert!(!b.battle_secs.contains_key(&15));
        // R15 进入战斗，先读到的是沿用下来的 208.76 / 203.6 —— 这是准备阶段的钟，
        // 既不能再写 R14，也不能当 R15 的时长
        assert!(b.absorb_phase(15, 6, Some((1, 208.76, Some(203.6)))));
        assert_eq!(b.battle_secs.get(&14), Some(&24.5));
        assert_eq!(b.game_secs.get(&14), Some(&45.0));
        // 钟回落到 0 才算真正开打
        b.absorb_phase(15, 6, Some((1, 0.55, Some(0.03))));
        b.absorb_phase(15, 6, Some((1, 40.58, Some(63.05))));
        assert_eq!(b.battle_secs.get(&15), Some(&40.58));
        assert_eq!(b.game_secs.get(&15), Some(&63.05));
        assert_eq!(b.battle_secs.get(&14), Some(&24.5));
        // 结算（state 7）同样封口：last 之后的任何读都不再改时长
        assert!(!b.absorb_phase(15, 7, Some((1, 40.7, Some(63.1)))));
        assert_eq!(b.battle_secs.get(&15), Some(&40.58));
        assert_eq!(b.game_secs.get(&15), Some(&63.05));
    }

    /// 同一回合里的**真实多段战斗**（作战 → 联防，都是战斗阶段）要累加；
    /// 只有「第一次回落前」的入场段才因为可能是备战尾巴而丢掉（ADR-0162 / 0163 / 0244）。
    #[cfg(target_os = "windows")]
    #[test]
    fn 同回合多段战斗累加_联防不再覆盖主战斗() {
        use super::RecBook;
        let mut b = RecBook::default();
        // 入场读到上一场留下的 37.37 / 37.4：先记作待定段，回落时整段丢掉
        assert!(b.absorb_phase(3, 4, Some((1, 37.4, Some(37.37)))));
        assert!(b.absorb_phase(3, 4, Some((1, 0.23, Some(0.20)))));
        assert_eq!(b.battle_secs.get(&3), Some(&0.23));
        assert_eq!(b.game_secs.get(&3), Some(&0.2));
        // 主战斗到 52.58 / 92.0
        b.absorb_phase(3, 4, Some((1, 52.58, Some(92.0))));
        assert_eq!(b.battle_secs.get(&3), Some(&52.58));
        assert_eq!(b.game_secs.get(&3), Some(&92.0));
        // 联防开始：游戏钟先掉到 0、实时钟这一拍还停在 52.58（实测会差一拍）。
        // 这一拍不能把主战斗的 92.0 冲掉；下一拍两边都回落才切段。
        assert!(!b.absorb_phase(3, 5, Some((1, 52.58, Some(0.0)))));
        assert_eq!(b.battle_secs.get(&3), Some(&52.58));
        assert_eq!(b.game_secs.get(&3), Some(&92.0));
        assert!(b.absorb_phase(3, 5, Some((1, 0.57, Some(0.53)))));
        assert!((*b.battle_secs.get(&3).unwrap() - (52.58 + 0.57)).abs() < 0.001);
        assert!((*b.game_secs.get(&3).unwrap() - (92.0 + 0.53)).abs() < 0.001);
        // 联防打到 28.5 / 28.45；离开战斗阶段 → 封口，两段相加
        b.absorb_phase(3, 5, Some((1, 28.5, Some(28.45))));
        assert!(!b.absorb_phase(4, 3, Some((1, 30.0, Some(30.0)))));
        let real = *b.battle_secs.get(&3).unwrap();
        let game = *b.game_secs.get(&3).unwrap();
        assert!((real - (52.58 + 28.5)).abs() < 0.001, "real={real}");
        assert!((game - (92.0 + 28.45)).abs() < 0.001, "game={game}");
        // 离开之后备战的钟再怎么涨都不算
        b.absorb_phase(4, 3, Some((1, 80.0, Some(160.0))));
        assert_eq!(b.battle_secs.get(&3), Some(&real));
        assert_eq!(b.game_secs.get(&3), Some(&game));
    }

    /// 游戏钟 `s_fixedPlayTime` 是 32.32 定点：低 32 位小数，除数 `2^32`。
    #[cfg(target_os = "windows")]
    #[test]
    fn 游戏钟定点数按_32_32_换算() {
        use super::fp_secs;
        assert_eq!(fp_secs(1i64 << 32), Some(1.0));
        assert_eq!(fp_secs(2i64 << 32), Some(2.0));
        let v = fp_secs((148.37f64 * 4_294_967_296.0) as i64).unwrap();
        assert!((v - 148.37).abs() < 0.01);
        assert_eq!(fp_secs(-1), None);
    }

    /// 盟约层数探针的日志行：只写「有人或有层」的槽，`id:层/人/激活`    #[cfg(target_os = "windows")]
    #[test]
    fn 盟约探针的日志行只写有人的槽() {
        use super::{prep_bonds_line, PrepBondEntry};
        let rows = vec![
            PrepBondEntry { id: 10, stack: 12, tmp: 0, chars: 3, active: true },
            PrepBondEntry { id: 4, stack: 0, tmp: 0, chars: 0, active: false },
            PrepBondEntry { id: 14, stack: 3, tmp: 2, chars: 2, active: false },
        ];
        assert_eq!(prep_bonds_line(&rows), "10:12/3/1 14:3+2/2/0");
        assert_eq!(prep_bonds_line(&[]), "-");
    }

    /// 盟约层数探针的返回形状（前端 `PrepBondProbe` 按这套键读）
    #[test]
    fn 盟约探针序列化成_camel_case() {
        use super::{PrepBondEntry, PrepBondProbe, PrepBondRow};
        let p = PrepBondProbe {
            ticks: 3,
            hits: 2,
            why: "entries=4 state=3 round=7".into(),
            rows: vec![PrepBondRow {
                round: 7,
                uid: 1,
                slot: 0x40,
                first: vec![PrepBondEntry { id: 3, stack: 12, tmp: 0, chars: 2, active: true }],
                last: vec![],
            }],
        };
        let v = serde_json::to_value(&p).unwrap();
        assert_eq!(v["ticks"], 3);
        assert_eq!(v["hits"], 2);
        assert_eq!(v["rows"][0]["round"], 7);
        assert_eq!(v["rows"][0]["slot"], 0x40);
        assert_eq!(v["rows"][0]["first"][0]["stack"], 12);
        assert_eq!(v["rows"][0]["first"][0]["tmp"], 0);
        assert_eq!(v["rows"][0]["first"][0]["chars"], 2);
        assert_eq!(v["rows"][0]["first"][0]["active"], true);
        assert!(v.get("ticks").is_some() && v["rows"][0].get("uid").is_some());
    }

    /// 层数表（`Records.bondLayers`）的落盘键名：前端按 `ident / layer / chars` 读
    #[test]
    fn 盟约层数表序列化成_camel_case() {
        use super::RecBondLayer;
        let v = serde_json::to_value(RecBondLayer {
            round: 7,
            owner: 2,
            ident: 13,
            layer: 42,
            tmp: 0,
            chars: 3,
            active: true,
        })
        .unwrap();
        assert_eq!(v["round"], 7);
        assert_eq!(v["owner"], 2);
        assert_eq!(v["ident"], 13);
        assert_eq!(v["layer"], 42);
        assert_eq!(v["tmp"], 0);
        assert_eq!(v["chars"], 3);
        assert_eq!(v["active"], true);
    }

    /// 层数表取**末拍**（回合结束时的层数）；末拍全是 0 时退回首拍；0/0 的槽不落。
    #[test]
    fn 盟约层数表取末拍并跳过空槽() {
        use super::{bond_layers_of, PrepBondEntry};
        let mut rows = std::collections::BTreeMap::new();
        rows.insert(
            (2, 1),
            (
                0x48,
                vec![PrepBondEntry { id: 1, stack: 10, tmp: 0, chars: 1, active: false }],
                vec![
                    PrepBondEntry { id: 1, stack: 12, tmp: 0, chars: 2, active: true },
                    PrepBondEntry { id: 13, stack: 0, tmp: 0, chars: 0, active: false },
                ],
            ),
        );
        rows.insert(
            (3, 2),
            (
                0x48,
                vec![PrepBondEntry { id: 13, stack: 5, tmp: 0, chars: 1, active: false }],
                Vec::new(),
            ),
        );
        let out = bond_layers_of(&rows);
        assert_eq!(out.len(), 2);
        assert_eq!(
            (out[0].round, out[0].owner, out[0].ident, out[0].layer, out[0].chars, out[0].active),
            (2, 1, 1, 12, 2, true)
        );
        assert_eq!((out[1].round, out[1].owner, out[1].ident, out[1].layer), (3, 2, 13, 5));
    }

    /// 同一只怪的两份来源对 `isToken` 有分歧时（2026-12-10 R3 自制投石机：服务端 true、
    /// 客户端 false），按 `(归属, 实例号)` 只记一条；换个实例号仍是两条。
    #[cfg(target_os = "windows")]
    #[test]
    fn 同一只怪不看_token_只记一条() {
        use super::{RecBook, RecEscape};
        let e = |inst: i32, token: bool| RecEscape {
            round: 3,
            owner: 3,
            enemy: "enemy_10162_mnctpt".into(),
            token,
            inst,
        };
        let mut b = RecBook::default();
        // 状态那份先到（token=true），客户端那份后到（token=false）→ 只留先到的一条
        assert_eq!(b.absorb(3, vec![], vec![e(213, true)], true, 3).len(), 1);
        assert_eq!(b.absorb(3, vec![], vec![e(213, false)], true, 3).len(), 0);
        assert_eq!(b.snapshot(3).escapes.len(), 1);
        assert!(b.snapshot(3).escapes[0].token, "token 取先到的那份");
        // 另一个实例号照常记
        assert_eq!(b.absorb(3, vec![], vec![e(214, false)], true, 3).len(), 1);
        assert_eq!(b.snapshot(3).escapes.len(), 2);
    }

    /// 召唤物实例号：高 16 位是 `extraEnemyIdentifier`，低 16 位是序号 / 标记（ADR-0153）。
    /// 样本取自 2026-12-10 20:05 那局：R6 的 4 只 = 35、R11 的 10 只 = 38。
    #[test]
    fn 召唤物按实例号高十六位查名字() {
        use super::{summon_ident, summon_name};
        use std::collections::BTreeMap;
        assert_eq!(summon_ident(2_294_020), 35);
        assert_eq!(summon_ident(2_490_625), 38);
        assert_eq!(summon_ident(393), 0);
        assert_eq!(summon_ident(0), 0);
        assert_eq!(summon_ident(-1), 0);
        let mut m = BTreeMap::new();
        m.insert(35, "enemy_1436_dsdivi".to_string());
        m.insert(38, "enemy_1220_dzoms_2".to_string());
        assert_eq!(summon_name(&m, 2_294_020).as_deref(), Some("enemy_1436_dsdivi"));
        assert_eq!(summon_name(&m, 2_490_625).as_deref(), Some("enemy_1220_dzoms_2"));
        assert_eq!(summon_name(&m, 393), None);
    }

    /// 召唤物名字补上之后：`enemy` 非空、`token` 仍然是 true（界面上还是「召唤」那一档）。
    #[test]
    fn 召唤物补名后仍标召唤() {
        use super::{summon_name, RecEscape};
        use std::collections::BTreeMap;
        let mut m = BTreeMap::new();
        m.insert(38, "enemy_1220_dzoms_2".to_string());
        let mut e = RecEscape {
            round: 11,
            owner: 3,
            enemy: String::new(),
            token: true,
            inst: 2_490_625,
        };
        if e.enemy.is_empty() {
            if let Some(n) = summon_name(&m, e.inst) {
                e.enemy = n;
                e.token = true;
            }
        }
        assert_eq!(e.enemy, "enemy_1220_dzoms_2");
        assert!(e.token);
    }

    /// 漏怪去重：**同一只怪（`enemyInstId`）整局只记一次** —— 两份来源都是整场累计列表，
    /// 后面每一拍都会重新读到同一只，键里带回合就会重复算（用户 2026-11-30 反馈的口径）。
    #[cfg(target_os = "windows")]
    #[test]
    fn 漏怪同一只整局只记一次() {
        use super::{RecBook, RecEscape};
        let e = |round: i32, inst: i32| RecEscape {
            round,
            owner: 3,
            enemy: "enemy_x".into(),
            token: false,
            inst,
        };
        let mut b = RecBook::default();
        assert_eq!(b.absorb(1, vec![], vec![e(1, 100)], true, 1).len(), 1);
        // 第 2 回合：累计列表把上一只又给了一遍 + 新漏 2 只 → 只新记 2 条
        assert_eq!(b.absorb(2, vec![], vec![e(2, 100), e(2, 101), e(2, 102)], true, 1).len(), 2);
        // 第 3 回合：列表没变 → 一条都不新记
        assert_eq!(b.absorb(3, vec![], vec![e(3, 100), e(3, 101), e(3, 102)], true, 1).len(), 0);
        assert_eq!(b.escapes.len(), 3);
        // 回合归到**第一次看到它的那一拍**
        let snap = b.snapshot(3);
        assert_eq!(snap.escapes.iter().filter(|x| x.round == 1).count(), 1);
        assert_eq!(snap.escapes.iter().filter(|x| x.round == 2).count(), 2);
    }

    /// `337` 正文解出来：实机样本 `0000012000` → inst 候选里有 288（`0x0120`）。
    ///
    /// 用户 2026-12-01：「自战漏只有数量，没有明细」—— 明细就是把正文里的 `enemyInstId`
    /// 拿同一回合「应出」的 `instIdList` 反查成敌人 id。这条钉住正文解码。
    #[test]
    fn 自战漏怪正文解出实例_id() {
        use super::{parse_337, pick_self_inst};
        let w = parse_337("0000012000").expect("5 字节正文");
        assert!(w.inst_candidates.contains(&288), "候选里应有 288：{:?}", w.inst_candidates);
        assert!(!w.token);
        // 没有「应出」映射时退到「最小的合理正整数」
        let (inst, enemy) = pick_self_inst(&w.inst_candidates, &std::collections::BTreeMap::new()).unwrap();
        assert_eq!(inst, 288);
        assert!(enemy.is_empty());
        // 有映射时按映射挑（哪怕候选里不止一个数）
        let mut map = std::collections::BTreeMap::new();
        map.insert(288, "enemy_10031_cnvsldx22".to_string());
        let (inst, enemy) = pick_self_inst(&w.inst_candidates, &map).unwrap();
        assert_eq!(inst, 288);
        assert_eq!(enemy, "enemy_10031_cnvsldx22");
        // 带召唤标记的样本（最后字节 = 1）
        let w = parse_337("000000fd01").expect("5 字节正文");
        assert!(w.token);
        // 召唤物的实例号是 32 位编码（`召唤者<<16 | 序号<<8 | 1`）：
        // 以前先按 u16 试会解成低 16 位，再被「≤1e6」的上限退到截断值。
        let w = parse_337("000a010101").expect("5 字节正文");
        assert!(w.token);
        assert_eq!(w.inst_candidates[0], 655617, "u32 排第一：{:?}", w.inst_candidates);
        // 2026-12-01 那局 R8 的四只召唤物（实机原文）：实例号 1310977 起，差 0x100
        for (i, hex) in ["0014010101", "0014020101", "0014030101", "0014040101"]
            .iter()
            .enumerate()
        {
            let w = parse_337(hex).expect("5 字节正文");
            assert!(w.token, "{hex}");
            let (inst, _) =
                pick_self_inst(&w.inst_candidates, &std::collections::BTreeMap::new()).unwrap();
            assert_eq!(inst, 1310977 + i as i32 * 256, "{hex} 该取完整的 32 位实例号");
        }
        assert!(parse_337("zz").is_none());
        assert!(parse_337("0011").is_none());
    }

    /// 自战漏名字的整场兜底：实例号整场唯一（召唤物是 32 位编码），所以别的回合读到的
    /// 流水条目也能补名字；但同一个实例对上了**不同**敌人就不用（宁可没有名字）。
    #[cfg(target_os = "windows")]
    #[test]
    fn 自战漏名字可跨回合但对不上就不用() {
        use super::{RecBook, RecEscape, RecSelfEscape};
        let esc = |round: i32, inst: i32, enemy: &str| RecEscape {
            round,
            owner: 2,
            enemy: enemy.into(),
            token: true,
            inst,
        };
        // 1310977 = 0x00140101：实机 R8 那只召唤物（32 位编码，以前被截成 257）
        let mut b = RecBook::default();
        b.note_self_escape(
            8,
            1310977,
            RecSelfEscape { enemy: String::new(), inst: 1310977, token: true },
        );
        // 流水在 R4 读到同一实例 → 整场反查表补上名字
        b.absorb(4, vec![], vec![esc(4, 1310977, "enemy_1502_dajun")], true, 1);
        assert_eq!(b.resolve_self_escapes(&Default::default()), 1);
        assert_eq!(b.self_escapes[&8].values().next().unwrap().enemy, "enemy_1502_dajun");
        // 同一个实例在别的回合对上另一个敌人 → 这张表不可信，不再用它
        let mut c = RecBook::default();
        c.note_self_escape(
            8,
            1310977,
            RecSelfEscape { enemy: String::new(), inst: 1310977, token: true },
        );
        c.absorb(4, vec![], vec![esc(4, 1310977, "enemy_a")], true, 1);
        c.absorb(6, vec![], vec![esc(6, 1310977, "enemy_b")], true, 1);
        assert_eq!(c.resolve_self_escapes(&Default::default()), 0);
        assert!(c.self_escapes[&8].values().next().unwrap().enemy.is_empty());
    }

    /// **布阵以「进入战斗后的那一拍」为准**（ADR-0117）：战斗里读到可信站位就锁定这一回合，
    /// 之后的备战 / 结算读到别的布阵（站位常是上一回合的残留）不再覆盖。
    #[cfg(target_os = "windows")]
    #[test]
    fn 布阵以进入战斗后的那一拍为准() {
        use super::{RecBoard, RecBook, RecChess};
        let board = |id: &str, pos: i32| RecBoard {
            index: 1,
            hp: 20,
            connect: Some(true),
            chess: vec![RecChess {
                id: id.into(),
                pos,
                pos_known: true,
                kind: 0,
                inst: 1,
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut b = RecBook::default();
        // 备战先写一版（还没锁定）
        b.absorb_at(14, vec![board("chess_a", 1)], vec![], true, 1, 3);
        // 进首领战：可信站位 → 覆盖并锁定
        b.absorb_at(14, vec![board("chess_b", 1)], vec![], true, 1, 6);
        // R15 备战 / 结算又读到一份别的（上一回合残留）→ 不许覆盖
        b.absorb_at(14, vec![board("chess_c", -1)], vec![], true, 1, 3);
        let snap = b.snapshot(1);
        let round = snap.players[0]
            .rounds
            .iter()
            .find(|r| r.round == 14)
            .expect("R14 那一行");
        assert_eq!(round.chess.len(), 1);
        assert_eq!(round.chess[0].id, "chess_b", "保留进入战斗后的那一拍");
        assert!(round.chess[0].pos > 0, "上阵 / 备战区没被翻回去");
    }

    /// 朝向原值也要入记录（ADR-0245）：与 `pos` 一起随回合布阵快照保存、锁定，
    /// 序列化后的键名是 `direction`。
    #[cfg(target_os = "windows")]
    #[test]
    fn 朝向原值随布阵入记录并锁定() {
        use super::{RecBoard, RecBook, RecChess};
        let board = |pos: i32, direction: i32| RecBoard {
            index: 1,
            hp: 20,
            connect: Some(true),
            chess: vec![RecChess {
                id: "chess_a".into(),
                pos,
                direction,
                pos_known: true,
                kind: 0,
                inst: 1,
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut b = RecBook::default();
        // 进首领战：可信站位 → 覆盖并锁定
        b.absorb_at(14, vec![board(262152, 1)], vec![], true, 1, 6);
        // 之后的备战 / 结算读到另一份布阵（棋子挪了位置也转了向）→ 不许覆盖
        b.absorb_at(14, vec![board(262153, 3)], vec![], true, 1, 3);
        let snap = b.snapshot(1);
        let round = snap.players[0]
            .rounds
            .iter()
            .find(|r| r.round == 14)
            .expect("R14 那一行");
        assert_eq!(round.chess[0].direction, 1, "保留进战斗那一拍的朝向");
        let v = serde_json::to_value(&snap).unwrap();
        assert_eq!(
            v["players"][0]["rounds"][0]["chess"][0]["direction"], 1,
            "朝向原值进存档，键名是 direction"
        );
    }

    /// 每回合生命首末：同一回合第一次读到记 `hpStart`，之后刷 `hpEnd` —— 两者之差就是掉血。
    #[cfg(target_os = "windows")]
    #[test]
    fn 每回合生命首末记掉血() {
        use super::{RecBoard, RecBook};
        let board = |hp: i32| RecBoard {
            index: 1,
            hp,
            connect: Some(true),
            ..Default::default()
        };
        let mut b = RecBook::default();
        b.absorb(3, vec![board(20)], vec![], true, 1);
        b.absorb(3, vec![board(18)], vec![], true, 1);
        b.absorb(3, vec![board(16)], vec![], true, 1);
        let snap = b.snapshot(1);
        let p = snap.players.iter().find(|p| p.index == 1).unwrap();
        let r = p.rounds.iter().find(|r| r.round == 3).unwrap();
        assert_eq!(r.hp_start, Some(20));
        assert_eq!(r.hp_end, Some(16));
    }

    /// 自战漏怪：`337` 每条记一只（按 `inst` 去重），映射晚一拍到也能把敌人 id 补上。
    #[cfg(target_os = "windows")]
    #[test]
    fn 自战漏怪一条一只并且能补敌人_id() {
        use super::{RecBoard, RecBook};
        let mut b = RecBook::default();
        b.absorb(
            5,
            vec![RecBoard { index: 1, hp: 20, ..Default::default() }],
            vec![],
            true,
            1,
        );
        // 正文先到、应出映射还没读到：先记「未识别」
        assert!(b.note_self_escape(5, 288, super::RecSelfEscape { enemy: String::new(), inst: 288, token: false }));
        // 同一条再来一次：不算新记
        assert!(!b.note_self_escape(5, 288, super::RecSelfEscape { enemy: String::new(), inst: 288, token: false }));
        // 下一拍映射到了 → 补上敌人 id
        let mut map = std::collections::BTreeMap::new();
        map.insert(288, "enemy_1299_ymkilr_2".to_string());
        assert_eq!(b.resolve_self_escapes(&map), 1);
        let snap = b.snapshot(1);
        let p = snap.players.iter().find(|p| p.index == 1).unwrap();
        let sl = p.self_leaks.iter().find(|r| r.round == 5).unwrap();
        assert_eq!(sl.count, 1);
        assert_eq!(sl.escapes.len(), 1);
        assert_eq!(sl.escapes[0].enemy, "enemy_1299_ymkilr_2");
        assert_eq!(sl.escapes[0].inst, 288);
    }

    /// 漏怪里的**召唤物**：客户端条目没有敌人名字、也认不出归属（2026-12-01 实机
    /// `+0x18` 不是 `enemy_*` 字符串），以前直接丢；现在按「自己 337 的实例集合」补归属。
    #[cfg(target_os = "windows")]
    #[test]
    fn 漏怪里的召唤物按实例补归属() {
        use super::{RecBook, RecEscape, RecSelfEscape};
        let mut b = RecBook::default();
        b.absorb(
            3,
            vec![super::RecBoard { index: 1, hp: 20, ..Default::default() }],
            vec![],
            true,
            1,
        );
        // 自己作战漏了一只召唤物（337 里是 655617）
        b.note_self_escape(
            3,
            655617,
            RecSelfEscape { enemy: String::new(), inst: 655617, token: true },
        );
        // 联防列表里同一条：没有敌人名字、归属未知（owner=0）
        let added = b.absorb(
            3,
            vec![],
            vec![RecEscape {
                round: 3,
                owner: 0,
                enemy: String::new(),
                token: true,
                inst: 655617,
            }],
            true,
            1,
        );
        assert_eq!(added.len(), 1, "召唤物条目要记进去");
        assert_eq!(added[0].owner, 1, "按自己 337 的实例补归属");
        assert!(added[0].token);
        // 认不出归属、实例也不在自己集合里的条目：宁可丢，不瞎安
        let none = b.absorb(
            3,
            vec![],
            vec![RecEscape {
                round: 3,
                owner: 0,
                enemy: String::new(),
                token: true,
                inst: 999999,
            }],
            true,
            1,
        );
        assert!(none.is_empty());
    }

    /// **单次最高与总输出各自取最大**（ADR-0146）：总输出是累计值，单次最高也是只增的，
    /// 但两者不是同一拍读到的 —— 后一拍总输出没变、单次更大时要跟上；反之后一拍总输出更大、
    /// 单次更小时不能把已经记下的最大值抹回去。
    #[cfg(target_os = "windows")]
    #[test]
    fn 单次最高各自取最大() {
        use super::{LiveCharOutput, RecBook};
        let row = |total: f64, hit: f64| LiveCharOutput {
            char_id: "char_129_bluep".into(),
            damage: total,
            max_hit: hit,
            by_type: vec![],
            summon: 0.0,
        };
        let mut b = RecBook::default();
        b.note_char_output(14, &[row(1000.0, 900.0)]);
        b.note_char_output(14, &[row(1000.0, 1200.0)]); // 总数没变、单次更大
        b.note_char_output(14, &[row(3000.0, 500.0)]); // 总数更大、单次更小
        let snap = b.snapshot(0);
        let r = snap.char_output.iter().find(|r| r.round == 14).unwrap();
        assert_eq!(r.damage, 3000.0, "总输出取最大");
        assert_eq!(r.max_hit, 1200.0, "单次最高取最大，不能被小值覆盖");
    }

    /// 每回合掉血以服务端那份表为准（`status+0x68`：`[uid, cost]`），同一回合取最大值。
    #[cfg(target_os = "windows")]
    #[test]
    fn 每回合掉血按生命首末记() {
        use super::{RecBoard, RecBook};
        let board = |hp: i32| RecBoard {
            index: 1,
            hp,
            connect: Some(true),
            ..Default::default()
        };
        let mut b = RecBook::default();
        // R6 里生命 29 → 28：这 -1 要记在 R6（用户 2026-12-01 核对：实际是在 R6 漏的怪）
        b.absorb(6, vec![board(29)], vec![], true, 1);
        b.absorb(6, vec![board(28)], vec![], true, 1);
        // 再进 R7（没掉血）
        b.absorb(7, vec![board(28)], vec![], true, 1);
        let snap = b.snapshot(1);
        let p = snap.players.iter().find(|p| p.index == 1).unwrap();
        assert_eq!(
            p.rounds.iter().find(|r| r.round == 6).unwrap().hp_lost,
            Some(1),
            "R6 掉 1 血"
        );
        assert_eq!(
            p.rounds.iter().find(|r| r.round == 7).unwrap().hp_lost,
            Some(0),
            "R7 没掉血"
        );
    }

    /// **回合边界掉血算回上一回合**：新回合第一拍读到 16、上一回合末 26 →
    /// 上一回合的 `hpEnd` 补成 16（2026-12-01 实机 R7 全员掉血就是这么丢的）。
    #[cfg(target_os = "windows")]
    #[test]
    fn 回合边界掉血算回上一回合() {
        use super::{RecBook, RecBoard};
        let mut b = RecBook::default();
        b.absorb(
            7,
            vec![RecBoard { index: 1, hp: 26, connect: Some(true), ..Default::default() }],
            vec![],
            true,
            1,
        );
        b.absorb(
            8,
            vec![RecBoard { index: 1, hp: 16, connect: Some(true), ..Default::default() }],
            vec![],
            true,
            1,
        );
        let snap = b.snapshot(1);
        let p = snap.players.iter().find(|p| p.index == 1).unwrap();
        let r7 = p.rounds.iter().find(|r| r.round == 7).unwrap();
        assert_eq!(r7.hp_end, Some(16), "掉血算在 R7");
        let r8 = p.rounds.iter().find(|r| r.round == 8).unwrap();
        assert_eq!(r8.hp_start, Some(16));
        assert_eq!(r8.hp_end, Some(16));
    }

    /// 掉线标记：`connectStateType=false` 第一次出现在 R9 → 卡上记 `R9 离线`；重连就清掉。
    #[cfg(target_os = "windows")]
    #[test]
    fn 掉线记第一次离线的回合() {
        use super::{RecBoard, RecBook};
        let board = |round_connect: bool| RecBoard {
            index: 2,
            hp: 15,
            connect: Some(round_connect),
            ..Default::default()
        };
        let mut b = RecBook::default();
        b.absorb(8, vec![board(true)], vec![], true, 1);
        b.absorb(9, vec![board(false)], vec![], true, 1);
        b.absorb(10, vec![board(false)], vec![], true, 1);
        let snap = b.snapshot(1);
        let p = snap.players.iter().find(|p| p.index == 2).unwrap();
        assert_eq!(p.online, Some(false));
        assert_eq!(p.offline_at, Some(9), "记第一次掉线那一回合");
        // 重连：离线标记清掉
        b.absorb(11, vec![board(true)], vec![], true, 1);
        let snap = b.snapshot(1);
        let p = snap.players.iter().find(|p| p.index == 2).unwrap();
        assert_eq!(p.online, Some(true));
        assert_eq!(p.offline_at, None);
    }

    /// 掉线后内存里那份是**冻结的旧数据**（用户 2026-12-01：「掉线后生命还在变吗？」——实测不变）：
    /// 每拍还能读到它，但不能再按新回合写进去，否则看板上退了的人每回合都满编。
    #[cfg(target_os = "windows")]
    #[test]
    fn 掉线后不再把冻结布阵写进新回合() {
        use super::{RecBoard, RecBook, RecChess};
        let board = |connect: bool| RecBoard {
            index: 2,
            hp: 15,
            connect: Some(connect),
            chess: vec![RecChess { id: "chess_a".into(), pos: 1, ..Default::default() }],
            ..Default::default()
        };
        let mut b = RecBook::default();
        // 第 9 回合掉线（这一拍的数据还是真的）
        b.absorb(9, vec![board(false)], vec![], true, 1);
        // 之后内存里还能读到同一条 —— 但不能再写进 R10 / R11
        b.absorb(10, vec![board(false)], vec![], true, 1);
        b.absorb(11, vec![board(false)], vec![], true, 1);
        let snap = b.snapshot(1);
        let p = snap.players.iter().find(|p| p.index == 2).unwrap();
        let rounds: Vec<i32> = p.rounds.iter().map(|r| r.round).collect();
        assert_eq!(rounds, vec![9], "掉线后不再写新回合");
        assert_eq!(p.offline_at, Some(9));
    }

    /// 323 `UseEquipUp`：道具 / 目标干员按本局实例表解析，落成 `Records.itemUses`（ADR-0225）。
    #[cfg(target_os = "windows")]
    #[test]
    fn 装备使用事件按实例表解析成_item_uses() {
        use super::{RecBoard, RecBook, RecChess};
        use crate::netsniff::ItemUseEvent;
        let mut b = RecBook::default();
        b.absorb(
            5,
            vec![RecBoard {
                index: 1,
                hp: 20,
                chess: vec![
                    RecChess { id: "chess_char_1_20_a".into(), kind: 0, inst: 90, ..Default::default() },
                    RecChess {
                        id: "chess_item_5_04_e_a".into(),
                        kind: 1,
                        inst: 91,
                        ..Default::default()
                    },
                ],
                ..Default::default()
            }],
            vec![],
            true,
            1,
        );
        // 这一拍道具已经消耗掉、布阵里没了：实例表还要能把实例对回道具 id
        b.absorb(
            5,
            vec![RecBoard {
                index: 1,
                hp: 20,
                chess: vec![RecChess {
                    id: "chess_char_1_20_a".into(),
                    kind: 0,
                    inst: 90,
                    ..Default::default()
                }],
                ..Default::default()
            }],
            vec![],
            true,
            1,
        );
        b.absorb_item_uses(
            5,
            1,
            vec![ItemUseEvent {
                ms: 0,
                char_inst: 90,
                equip_inst: 91,
                is_change: false,
                unload_inst: -1,
            }],
        );
        let snap = b.snapshot(1);
        assert_eq!(snap.item_uses.len(), 1);
        let u = &snap.item_uses[0];
        assert_eq!(
            (
                u.round,
                u.item.as_str(),
                u.target.as_str(),
                u.item_inst,
                u.target_inst
            ),
            (5, "chess_item_5_04_e_a", "chess_char_1_20_a", 91, 90)
        );
        let v = serde_json::to_value(&snap).unwrap();
        assert_eq!(v["itemUses"][0]["item"], "chess_item_5_04_e_a");
        assert_eq!(v["itemUses"][0]["target"], "chess_char_1_20_a");
        assert!(v.get("item_uses").is_none(), "不许漏出 snake_case");

        // 道具实例解析不到的不记（不拿实例号冒充 id）
        let mut miss = RecBook::default();
        miss.absorb_item_uses(
            5,
            1,
            vec![ItemUseEvent {
                ms: 0,
                char_inst: 90,
                equip_inst: 999,
                is_change: false,
                unload_inst: -1,
            }],
        );
        assert!(miss.snapshot(1).item_uses.is_empty());

        // 回合号没读到（0）也不记
        let mut no_round = RecBook::default();
        no_round.inst_chess.insert((1, 91), "chess_item_5_04_e_a".into());
        no_round.absorb_item_uses(
            0,
            1,
            vec![ItemUseEvent {
                ms: 0,
                char_inst: 90,
                equip_inst: 91,
                is_change: false,
                unload_inst: -1,
            }],
        );
        assert!(no_round.snapshot(1).item_uses.is_empty());
    }

    #[test]
    fn 客户端金币差写进_item_uses() {
        use super::{RecBook, RecItemUse};
        let row = |round| RecItemUse {
            round,
            item: "chess_item_3_11_e_a".into(),
            target: String::new(),
            item_inst: 1,
            target_inst: 0,
            coin_before: None,
            coin_after: None,
        };
        let mut b = RecBook::default();
        // 这一拍已经变了：直接写 before / after
        b.item_uses.push(row(5));
        b.start_coin_probe(0, Some(11), Some(16));
        assert_eq!(b.item_uses[0].coin_before, Some(11));
        assert_eq!(b.item_uses[0].coin_after, Some(16));
        assert!(b.coin_probes.is_empty());
        // 这一拍还没变：挂起，后面变了才写 after
        b.item_uses.push(row(5));
        b.start_coin_probe(1, Some(7), Some(7));
        assert_eq!(b.item_uses[1].coin_before, Some(7));
        assert_eq!(b.item_uses[1].coin_after, None);
        assert_eq!(b.coin_probes.len(), 1);
        b.poll_coin_probes(5, Some(11));
        assert_eq!(b.item_uses[1].coin_after, Some(11));
        assert!(b.coin_probes.is_empty());
        // 换回合才变：放弃（不让下一回合的收支冒充这次金币）
        b.item_uses.push(row(6));
        b.start_coin_probe(2, Some(7), Some(7));
        b.poll_coin_probes(7, Some(9));
        assert_eq!(b.item_uses[2].coin_after, None);
        assert!(b.coin_probes.is_empty());
        // 一直不变：超时收掉，after 仍为空
        b.item_uses.push(row(7));
        b.start_coin_probe(3, Some(7), Some(7));
        for _ in 0..super::COIN_GAIN_TIMEOUT_TICKS {
            b.poll_coin_probes(7, Some(7));
        }
        assert_eq!(b.item_uses[3].coin_after, None);
        assert!(b.coin_probes.is_empty());
    }

    /// 商店流水的落盘形状（ADR-0232）：camelCase、同 `(round, seq)` 去重、按 seq 排、回合号自带。
    #[test]
    fn 商店事件落成_记录_且同刷新去重() {
        use super::{RecBook, RecShopGood};
        use crate::netsniff::{
            ShopBuyEvent, ShopEvents, ShopGoodEvent, ShopRefreshEvent, ShopSellEvent,
        };
        let refresh = |round: i32, seq: i32| ShopRefreshEvent {
            round,
            seq,
            level: 4,
            coin: 6,
            upgrade_price: 8,
            refresh_price: 1,
            goods_type: 0,
            free_refresh_cnt: 0,
            special_refresh: false,
            goods: vec![
                ShopGoodEvent { slot: 0, chess: 116, price: 2, frozen: false },
                ShopGoodEvent { slot: 1, chess: 92, price: 3, frozen: true },
            ],
        };
        let mut b = RecBook::default();
        b.absorb_shop_events(ShopEvents {
            refreshes: vec![refresh(5, 4)],
            buys: vec![ShopBuyEvent {
                round: 5,
                seq: 4,
                slot: 0,
                is_special: false,
                chess: 116,
                price: 2,
            }],
            sells: vec![ShopSellEvent {
                round: 5,
                seq: 4,
                inst: 90,
                chess: 92,
                price: 1,
            }],
        });
        let snap = b.snapshot(1);
        assert_eq!(snap.shop_refreshes.len(), 1);
        assert_eq!(snap.shop_buys.len(), 1);
        assert_eq!(snap.shop_sells.len(), 1);
        assert_eq!(
            (
                snap.shop_refreshes[0].round,
                snap.shop_refreshes[0].seq,
                snap.shop_refreshes[0].level,
                snap.shop_refreshes[0].coin,
                snap.shop_refreshes[0].upgrade_price,
                snap.shop_refreshes[0].refresh_price,
                snap.shop_refreshes[0].free_refresh_cnt,
            ),
            (5, 4, 4, 6, 8, 1, 0)
        );
        assert_eq!(
            snap.shop_refreshes[0].goods[1],
            RecShopGood { slot: 1, chess: 92, price: 3, frozen: true }
        );
        let v = serde_json::to_value(&snap).unwrap();
        assert_eq!(v["shopRefreshes"][0]["seq"], 4);
        assert_eq!(v["shopRefreshes"][0]["upgradePrice"], 8);
        assert_eq!(v["shopRefreshes"][0]["goods"][0]["chess"], 116);
        assert_eq!(v["shopRefreshes"][0]["goods"][1]["frozen"], true);
        assert_eq!(v["shopBuys"][0]["isSpecial"], false);
        assert_eq!(v["shopBuys"][0]["chess"], 116);
        assert_eq!(v["shopBuys"][0]["price"], 2);
        assert_eq!(v["shopSells"][0]["inst"], 90);
        assert_eq!(v["shopSells"][0]["price"], 1);
        assert!(v.get("shop_refreshes").is_none(), "不许漏出 snake_case");

        // 同一个 (round, seq) 再来（306 的重复推送）：不新增，也不改已记的那一版
        let mut dup = refresh(5, 4);
        dup.goods.truncate(1);
        b.absorb_shop_events(ShopEvents { refreshes: vec![dup], ..Default::default() });
        let snap = b.snapshot(1);
        assert_eq!(snap.shop_refreshes.len(), 1);
        assert_eq!(snap.shop_refreshes[0].goods.len(), 2, "首次记下的整店不能被后来的少货覆盖");

        // 新 seq 才新增；快照按 (round, seq) 排好（这里故意先喂 seq 7 再喂 seq 6）
        b.absorb_shop_events(ShopEvents {
            refreshes: vec![refresh(5, 7), refresh(5, 6)],
            ..Default::default()
        });
        let snap = b.snapshot(1);
        let seqs: Vec<i32> = snap.shop_refreshes.iter().map(|r| r.seq).collect();
        assert_eq!(seqs, vec![4, 6, 7]);

        // 回合号不在 1..=15：不记（买卖同样过滤）
        b.absorb_shop_events(ShopEvents {
            refreshes: vec![refresh(0, 1)],
            buys: vec![ShopBuyEvent {
                round: 16,
                seq: 1,
                slot: 0,
                is_special: false,
                chess: 116,
                price: 2,
            }],
            ..Default::default()
        });
        assert_eq!(b.snapshot(1).shop_refreshes.len(), 3);
        assert_eq!(b.snapshot(1).shop_buys.len(), 1);
    }
}

/// 「每回合出怪必须稳定」（用户 2026-11-30）—— 累计合并的回归对拍。
///
/// 这些用例钉的是**同一局里只增不减**：回合不消失、行不消失、每回合类型定下来就不换、
/// 权威行能纠正类型、换局才整份换。实机抖动就是这几条被破坏时的表现。
#[cfg(all(test, target_os = "windows"))]
mod merge_rounds_tests {
    use std::collections::BTreeMap;

    use super::{display_round_of, union_round_rows, LiveRound};

    fn row(key: &str, count: i32, action: i32, kind: i32) -> LiveRound {
        LiveRound {
            key: key.into(),
            count,
            action,
            kind,
        }
    }

    fn map(rows: Vec<(u32, Vec<LiveRound>)>) -> BTreeMap<u32, Vec<LiveRound>> {
        rows.into_iter().collect()
    }

    /// 展示归一：一回合只留主类型行；SPECIAL 串场不参与投票，别的类混进来被丢掉。
    #[test]
    fn 展示归一按主类型留行() {
        let rows = vec![
            row("enemy_special", 9, 0, 1),
            row("enemy_a", 2, 0, 3),
            row("enemy_b", 1, 1, 4),
        ];
        let out = display_round_of(&rows);
        assert!(out.iter().all(|r| r.kind == 3), "{out:?}");
        assert!(!out.iter().any(|r| r.key == "enemy_special"));
    }

    /// 同一 (action,key,kind) 只数取大；非敌人键挡掉。
    #[test]
    fn 行并集去重且忽略非敌人键() {
        let rows = vec![
            row("baseForceLevel", 2, 1, 3),
            row("enemy_a", 5, 0, 2),
            row("enemy_a", 1, 0, 2),
        ];
        let out = union_round_rows(&[], &rows, Some(2));
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(out[0].key, "enemy_a");
        assert_eq!(out[0].count, 5);
    }

    /// **换回合前客户端先把下一回合的行填进 `status.roundEnemies`**（ADR-0090）。
    ///
    /// 2026-12-05 实机（seed -1952811857，boss_1 / 隐秘核心 boss_15，3 类 DOT / FLY / REFLECTION）：
    /// R14 备战 / 作战读到的都是 FLY 那批（`妖怪MKII×14` + `重装防御组长×14`）；R14 打完那一拍
    /// 批次已经换成 R15 的 `深池侦察犬×30 / 假想敌：丛生×6`，而 `status.round` 还是 14，0.5 s 后才翻。
    /// 早先把整批挂到当前回合，R14 的类型当场从 FLY 翻成 REFLECTION，
    /// 回合计数就成了「飞行 2/3、折射 4/3」（`hudRun.battleSig` 里 `14:REFLECTION|15:REFLECTION`）。
    #[test]
    fn 下一回合的批次不能当成本回合() {
        use super::auth_rows_of_round;
        // 服务端批次按行自己的 round 分好桶：R14 是飞行，R15 是折射 + 致命
        let status = map(vec![
            (
                14,
                vec![
                    row("enemy_1005_yokai_2", 14, 0, 2),
                    row("enemy_1006_shield_2", 14, 1, 4),
                ],
            ),
            (
                15,
                vec![
                    row("enemy_1165_duhond", 30, 0, 7),
                    row("enemy_9040_accrit", 6, 1, 8),
                ],
            ),
        ]);
        // 还在 R14：只收 R14 自己的两条，R15 那批一行都不能进来
        let auth14 = auth_rows_of_round(&status, 14);
        assert_eq!(auth14.len(), 2, "R14 的权威行只能是它自己的：{auth14:?}");
        assert!(
            auth14.iter().any(|r| r.key == "enemy_1005_yokai_2" && r.kind == 2),
            "R14 那批里有飞行：{auth14:?}"
        );
        assert!(!auth14.iter().any(|r| r.key == "enemy_1165_duhond"));
        // 回合号真的翻到 15 之后才收那一批
        let auth15 = auth_rows_of_round(&status, 15);
        assert_eq!(auth15.len(), 2, "R15 自己的两条：{auth15:?}");
        assert!(auth15.iter().any(|r| r.key == "enemy_1165_duhond"));
        // 没读到回合（0）/ 结算后越界：一条都不当权威，交给链上那份 / 累计那份
        assert!(auth_rows_of_round(&status, 0).is_empty());
        assert!(auth_rows_of_round(&status, 16).is_empty());
    }

    /// **首领输出按 `(回合, 玩家, 棋子)` 取最大值**（ADR-0116）。
    ///
    /// `bossDamageList` 在开战前被 `ClearBossDamageList` 清空、收场那几拍可能读到空表 / 小值，
    /// 所以同一键只增不减；R14 与 R15 是两个键，不能相加。
    #[test]
    fn 首领输出按回合取最大值() {
        use super::{LiveBossDamageRow, LiveBossPlayerDamage, LivePlayer, RecBook};
        let row1 = LiveBossDamageRow { uid: 1, chess: 143, damage: 100 };
        let row2 = LiveBossDamageRow { uid: 2, chess: 7, damage: 50 };
        let mut b = RecBook::default();
        b.absorb_boss_damage(14, &[row1.clone(), row2.clone()], 1000, &[], 1.0);
        // 清表后的抖动值不许把已记下的数改小；生命同理取最大
        b.absorb_boss_damage(14, &[LiveBossDamageRow { uid: 1, chess: 143, damage: 80 }], 900, &[], 0.6);
        let rec = b.snapshot(1);
        assert_eq!(rec.boss_damage.len(), 2, "{:?}", rec.boss_damage);
        let me = rec
            .boss_damage
            .iter()
            .find(|r| r.owner == 1 && r.chess == 143)
            .expect("P1 的那一行");
        assert_eq!(me.damage, 100);
        assert_eq!(rec.boss_damage[0].damage, 100, "同回合按伤害降序");
        assert_eq!(rec.boss_hp.len(), 1);
        assert_eq!(rec.boss_hp[0].round, 14);
        assert_eq!(rec.boss_hp[0].hp, 1000);
        assert!((rec.boss_hp[0].ratio.unwrap() - 0.6).abs() < 1e-6, "血条取最低剩余比例");

        // 下一回合的榜单是另一份：不合并上一回合的行
        b.absorb_boss_damage(
            15,
            &[LiveBossDamageRow { uid: 1, chess: 143, damage: 30 }],
            2000,
            &[LiveBossPlayerDamage { uid: 1, ratio: 0.25, damage: 500 }],
            0.75,
        );
        // 服务端「每人对领袖伤害」（ADR-0204 §16 / ADR-0223）：同一键取最大
        b.absorb_boss_server(
            14,
            &[
                LivePlayer { uid: 1, boss_damage: 400, ..Default::default() },
                LivePlayer { uid: 2, boss_damage: 90, ..Default::default() },
            ],
        );
        b.absorb_boss_server(
            14,
            &[LivePlayer { uid: 1, boss_damage: 350, ..Default::default() }],
        );
        let rec = b.snapshot(1);
        assert_eq!(rec.boss_damage.iter().filter(|r| r.round == 15).count(), 1);
        assert_eq!(rec.boss_hp.len(), 2);
        assert!((rec.boss_hp[1].ratio.unwrap() - 0.75).abs() < 1e-6);
        assert_eq!(rec.boss_players.len(), 1);
        assert!((rec.boss_players[0].ratio - 0.25).abs() < 1e-9);
        assert_eq!(rec.boss_players[0].damage, 500);
        assert_eq!(rec.boss_server_damage.len(), 2, "{:?}", rec.boss_server_damage);
        let me = rec
            .boss_server_damage
            .iter()
            .find(|r| r.round == 14 && r.owner == 1)
            .expect("P1 的服务端伤害");
        assert_eq!(me.damage, 400, "同一键取最大");
    }

    /// **链上阶段头决定要不要单独收**（ADR-0148）：`state` / `round` 必须对上，
    /// `forceEndTs` 允许 0（R1 还没写）或 ±2 s（客户端滞后一拍），差更多就不算。
    #[cfg(target_os = "windows")]
    #[test]
    fn 链上阶段头决定要不要单独收() {
        use super::status_chain_match;
        let mut buf = vec![0u8; 0x40];
        buf[0x14..0x18].copy_from_slice(&6i32.to_le_bytes()); // state
        buf[0x18..0x20].copy_from_slice(&15u64.to_le_bytes()); // round
        buf[0x20..0x28].copy_from_slice(&1_796_800_000i64.to_le_bytes()); // forceEndTs
        assert!(status_chain_match(&buf, 0, (6, 15, 1_796_800_000)));
        assert!(status_chain_match(&buf, 0, (6, 15, 1_796_800_002)), "±2 s 内算对上");
        assert!(!status_chain_match(&buf, 0, (6, 15, 1_796_800_003)), "差 3 s 不算");
        assert!(!status_chain_match(&buf, 0, (6, 14, 1_796_800_000)), "回合不对");
        assert!(!status_chain_match(&buf, 0, (3, 15, 1_796_800_000)), "阶段不对");
        // 0 时间戳：R1 开打前服务端还没写，只按 state + round 认
        buf[0x20..0x28].copy_from_slice(&0i64.to_le_bytes());
        assert!(status_chain_match(&buf, 0, (6, 15, 1_796_800_000)));
    }

    /// 状态候选分桶（ADR-0149）：类指针命中的那批不该被 20,000 上限截掉。
    ///
    /// 2026-12-10 03:0x 那局的现场：候选 63,604 个、真身排在后面被截掉；链上那批又因为
    /// 客户端状态滞后一拍（对象 state=2、链上 3）是空的 —— 两条老路都没把它带进来。
    #[test]
    fn 状态候选按类指针优先分桶() {
        use super::{status_bucket, StatusBucket};
        const CLS: u64 = 0x3185_800D0;
        // 类指针命中：哪怕普通候选已经顶满，也照样收
        assert_eq!(
            status_bucket(CLS, CLS, false, 0, 0, 100_000),
            StatusBucket::Exact
        );
        // 链上对不上（滞后一拍）也不影响：这一批本来就不看链
        assert_eq!(
            status_bucket(CLS, CLS, false, 3, 0, 63_604),
            StatusBucket::Exact
        );
        // 不是这个类：退回链上 / 普通桶
        assert_eq!(
            status_bucket(0x1234, CLS, true, 0, 0, 100_000),
            StatusBucket::Chain
        );
        assert_eq!(
            status_bucket(0x1234, CLS, false, 0, 0, 99_999),
            StatusBucket::Plain
        );
        assert_eq!(
            status_bucket(0x1234, CLS, false, 0, 0, 100_000),
            StatusBucket::Drop
        );
        // 还不知道类指针（0）：老口径，链上优先
        assert_eq!(
            status_bucket(0x1234, 0, true, 0, 0, 100_000),
            StatusBucket::Chain
        );
        // 类指针那一桶自身的防御性上限满了，才轮到别的桶
        assert_eq!(
            status_bucket(CLS, CLS, true, 4096, 0, 0),
            StatusBucket::Chain
        );
    }

    /// 只拿到状态对象时要不要继续全量找上下文（ADR-0246）。
    ///
    /// 高压复现：重启 HUD 后 worker 从没见过 scene / root（`had_strong=false`），
    /// 只选到了 status、`center=false` 就被采用，之后 layout 读不到 DataCenter，
    /// 从 R2 到 R6 输出一直为 0。没见过强身份也必须再找几次。
    #[test]
    fn 只选中状态对象时继续全量补上下文() {
        use super::should_retry_weak_scan;
        // 加压复现现场：没见过强身份、只有 status、没有 DataCenter → 要重扫
        assert!(should_retry_weak_scan(false, false, true, false, 0));
        // 连试 3 次仍然只有 status → 认了（R15 场景本就会没，不能无限全量）
        assert!(!should_retry_weak_scan(false, false, true, false, 3));
        // 准备阶段只有 DataCenter（没有 status）：不该为了找强身份空转
        assert!(!should_retry_weak_scan(false, false, false, true, 0));
        // 有状态也有 DataCenter：输出有来源，不必重扫
        assert!(!should_retry_weak_scan(false, false, true, true, 0));
        // 这一局见过强身份、后来只扫到状态：沿用原来的 3 次重扫
        assert!(should_retry_weak_scan(true, false, true, true, 2));
        assert!(!should_retry_weak_scan(true, false, true, true, 3));
        // 强身份还在：第 0 次也不重扫
        assert!(!should_retry_weak_scan(false, true, true, false, 0));
    }

    /// 类指针跨 HUD 重启缓存（ADR-0152；ADR-0247 加了服务类）：写出去的四个地址能原样读回来。
    #[test]
    fn 类指针缓存能往返() {
        let s = super::render_classes(0x3185_800D0, 0x2A12_3450, 0x2A12_3460, 0x7B39_B100);
        assert_eq!(
            super::parse_classes(&s),
            (0x3185_800D0, 0x2A12_3450, 0x2A12_3460, 0x7B39_B100)
        );
        assert_eq!(super::parse_classes("status=0x10\n"), (0x10, 0, 0, 0));
        // 旧格式（没有 service 行）照样能读
        assert_eq!(
            super::parse_classes("status=0x10\nproto=0x20\nallstate=0x30\n"),
            (0x10, 0x20, 0x30, 0)
        );
        assert_eq!(super::parse_classes("垃圾=zzz\n"), (0, 0, 0, 0));
    }

    /// 协议槽偏移（ADR-0152）：302 读 `+0x18`，300 读 `+0x18+0x48`。
    #[test]
    fn 协议对象上的状态槽偏移() {
        assert_eq!(super::PROTO_STATUS_OFF, 0x18);
        assert_eq!(super::ALLSTATE_STATUS_OFF, 0x60);
    }

    /// 提示档够不够用（ADR-0150）：「没扫到服务端状态」时，只有排期表不算命中。
    ///
    /// 2026-12-10 04:10 那局：状态对象在提示窗口外，提示档每趟都扫到排期表就 return，
    /// 提示档只认「有本局身份」；为「没扫到状态」来的这一趟还必须带回状态对象。
    #[test]
    fn 没扫到状态时提示档不算命中() {
        use super::hint_enough;
        // 有身份 = 命中
        assert!(hint_enough(false, false, true));
        // 为「没扫到状态」来的：同一份结果（无状态）不能收 → 必须退全量
        assert!(!hint_enough(true, false, true));
        // 带回状态就收
        assert!(hint_enough(true, true, true));
        // 没身份：不收
        assert!(!hint_enough(false, true, false));
    }

    /// **换一场战斗，榜单要整份顶掉**（ADR-0147）。
    ///
    /// 2026-12-10 那局的实际形状：R14 收尾那几拍（回合号已经翻到 15、客户端还没清 `bossDamageList`）
    /// 被记成 R15 的榜，总量比 R15 真榜还大 —— 旧规则「只增不减」于是把真榜挡在门外，
    /// 记录页上两回合显示同一张榜（R15 的鸿雪 890 万被写成 420 万）。
    #[test]
    fn 换战斗的榜单顶掉上一场的冒充() {
        use super::{LiveBossDamageRow, RecBook};
        let row = |uid: i32, chess: i32, damage: i64| LiveBossDamageRow { uid, chess, damage };
        let mut b = RecBook::default();
        // R14：贝洛内 900 万 / 鸿雪 420 万，这场首领总生命 2628 万
        b.absorb_boss_damage(14, &[row(1, 113, 9_000_000), row(4, 227, 4_200_000)], 26_285_550, &[], -1.0);
        // 回合号翻到 15、表还没清：上一场的收尾数被记到 R15
        b.absorb_boss_damage(15, &[row(1, 113, 9_380_000), row(4, 227, 4_200_000)], 26_285_550, &[], -1.0);
        // R15 真开打：总生命涨到 3237 万。这一拍可能还挂着上一场那份
        b.absorb_boss_damage(15, &[row(1, 113, 9_380_000)], 32_372_730, &[], -1.0);
        // 下一拍才是 R15 的真榜
        b.absorb_boss_damage(15, &[row(4, 227, 8_900_000), row(1, 114, 2_330_000)], 32_372_730, &[], -1.0);
        let rec = b.snapshot(0);
        let r15: Vec<_> = rec.boss_damage.iter().filter(|r| r.round == 15).collect();
        assert_eq!(r15.len(), 2, "R15 只剩真榜那两行：{r15:?}");
        assert_eq!((r15[0].owner, r15[0].chess), (4, 227), "R15 第一是 P4 的鸿雪");
        assert_eq!(r15[0].damage, 8_900_000);
        // R14 那份不受影响
        let r14: Vec<_> = rec.boss_damage.iter().filter(|r| r.round == 14).collect();
        assert_eq!(r14[0].damage, 9_000_000);
    }
}

#[cfg(test)]
mod settle_kind_tests {
    use super::{settle_kind, RecSettleBoss};

    fn boss(id: &str, dead: bool, hidden: bool) -> RecSettleBoss {
        RecSettleBoss {
            boss_id: id.into(),
            dead,
            hidden,
        }
    }

    /// 两个首领都死了 = R14 + R15 全通（2026-12-12 00:38 那局的实测形状：
    /// `bossSettleRecords` 两条，第 `+0x18` 个 int 是 `1` 和 `257`）
    #[test]
    fn 隐秘首领死了就是全通() {
        let b = [boss("boss_4", true, false), boss("boss_9", true, true)];
        assert_eq!(settle_kind(15, Some(1), &b), "hideWin");
    }

    /// 普通首领死了、隐秘没死 = 折在 R15
    #[test]
    fn 折在隐秘核心() {
        let b = [boss("boss_4", true, false), boss("boss_9", false, true)];
        assert_eq!(settle_kind(15, Some(0), &b), "hideFail");
    }

    /// 只有普通首领、没死 = 折在 R14
    #[test]
    fn 折在最终攻势() {
        let b = [boss("boss_4", false, false)];
        assert_eq!(settle_kind(14, Some(0), &b), "normFail");
    }

    /// 只有普通首领、死了 = R14 过了但没进隐秘核心
    #[test]
    fn 只打了最终攻势() {
        let b = [boss("boss_4", true, false)];
        assert_eq!(settle_kind(14, Some(1), &b), "normWin");
    }

    /// 前 13 回合阵亡：没有首领记录，死在哪一回合就写哪一回合
    #[test]
    fn 前十三回合阵亡() {
        assert_eq!(settle_kind(9, Some(0), &[]), "earlyFail");
        assert_eq!(settle_kind(13, None, &[]), "earlyFail");
    }

    /// 其它形状（没有首领记录又不是提前阵亡 / `settleState=SUCCESS` 却没首领）不下结论
    #[test]
    fn 读不懂就不下结论() {
        assert_eq!(settle_kind(15, Some(1), &[]), "unknown");
        assert_eq!(settle_kind(0, Some(0), &[]), "unknown");
    }

    /// 落盘的键名是前端 / `history.rs` 一起认的契约：`settle.kind / round / bosses[].bossId / hidden`
    #[test]
    fn 结算结果的_json_键名() {
        use super::{RecSettle, Records};
        let r = Records {
            settle: Some(RecSettle {
                round: 15,
                state: Some(1),
                bosses: vec![boss("boss_9", true, true)],
                kind: "hideWin".into(),
            }),
            ..Default::default()
        };
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v["settle"]["kind"], "hideWin");
        assert_eq!(v["settle"]["round"], 15);
        assert_eq!(v["settle"]["state"], 1);
        assert_eq!(v["settle"]["bosses"][0]["bossId"], "boss_9");
        assert_eq!(v["settle"]["bosses"][0]["dead"], true);
        assert_eq!(v["settle"]["bosses"][0]["hidden"], true);
    }

    #[test]
    fn 结算称号的_json_键名() {
        use super::{RecTitle, Records};
        let r = Records {
            titles: vec![RecTitle {
                owner: 2,
                uid: "341838758".into(),
                pic: "comment_icon_1_2".into(),
            }],
            ..Default::default()
        };
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v["titles"][0]["owner"], 2);
        assert_eq!(v["titles"][0]["uid"], "341838758");
        assert_eq!(v["titles"][0]["pic"], "comment_icon_1_2");
    }

    /// 补写只替换 `"titles": []` 的方括号内容，其余字节不动（ADR-0192）。
    #[cfg(target_os = "windows")]
    #[test]
    fn 称号补写只动_titles_数组() {
        use super::{patch_saved_titles, RecTitle};
        let dir = std::env::temp_dir().join(format!("sph-titles-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("m.json");
        let before = "{\n  \"records\": {\n    \"titles\": [],\n    \"x\": 1\n  }\n}\n";
        std::fs::write(&path, before).unwrap();
        let titles = vec![RecTitle {
            owner: 1,
            uid: "u".into(),
            pic: "comment_icon_1_2".into(),
        }];
        assert!(patch_saved_titles(path.to_str().unwrap(), &titles));
        let after = std::fs::read_to_string(&path).unwrap();
        // 只比**语义**：补写是把 `[]` 换成序列化后的数组，冒号后那个空格属于原文，按设计不被吃掉
        // （2026-12-13 CI 上第一次真跑这条断言：写死的 `"titles":[{…}]` 少了那个空格，一直是红的）
        let v: serde_json::Value = serde_json::from_str(&after).unwrap();
        let got = v["records"]["titles"].as_array().unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0]["owner"], 1);
        assert_eq!(got[0]["uid"], "u");
        assert_eq!(got[0]["pic"], "comment_icon_1_2");
        // 其余字节原样：缩进与 `"x": 1` 都没被重排
        assert!(after.contains("\"x\": 1"));
        assert!(after.starts_with("{\n  \"records\": {\n"));

        // 新 gzip 存档同样只替换解压后文本里的 titles 方括号，再压回去。
        let gz_path = dir.join("m2.json.gz");
        let before_value: serde_json::Value = serde_json::from_str(before).unwrap();
        let gz_before = crate::matchfile::encode_match_document(&before_value).unwrap();
        std::fs::write(&gz_path, gz_before).unwrap();
        assert!(patch_saved_titles(gz_path.to_str().unwrap(), &titles));
        let gz_after = crate::matchfile::decode_json_bytes(
            &std::fs::read(&gz_path).unwrap(),
        )
        .unwrap();
        let v: serde_json::Value = serde_json::from_slice(&gz_after).unwrap();
        assert_eq!(v["records"]["titles"].as_array().unwrap().len(), 1);
        assert!(String::from_utf8(gz_after).unwrap().contains("\"x\":1"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod help_kill_tests {
    use super::{help_kill_key, help_kill_line, HelpKill};

    fn sample() -> HelpKill {
        HelpKill {
            killed_by_player: 3,
            owner: 2,
            enemy_inst: 123,
            enemy_id: "enemy_1116_liprr".into(),
            token: false,
            attacker_inst: 456,
            damage_src: 1,
        }
    }

    /// 探针日志一行要能直接对出：谁杀的 / 哪只棋子 / 伤害源 / 怪归谁 / 哪只怪。
    #[test]
    fn 联防击杀行写出击杀者归属与棋子() {
        let line = help_kill_line(12, &sample());
        assert!(line.starts_with("[helpkill] R12 "), "{line}");
        assert!(line.contains("killedByPlayer=P3"), "{line}");
        assert!(line.contains("attackerInst=456"), "{line}");
        assert!(line.contains("damageSrc=1"), "{line}");
        assert!(line.contains("owner=P2"), "{line}");
        assert!(line.contains("enemyInst=123"), "{line}");
        assert!(line.contains("enemy=enemy_1116_liprr"), "{line}");
    }

    /// 同一只怪只记一次；实例号缺失时才退回下标（免得把两个「0 号」并成一条）。
    #[test]
    fn 联防击杀去重按敌人实例() {
        let a = sample();
        assert_eq!(help_kill_key(0, &a), help_kill_key(1, &a));
        let mut no_inst = sample();
        no_inst.enemy_inst = 0;
        assert_ne!(help_kill_key(0, &no_inst), help_kill_key(1, &no_inst));
        assert_ne!(help_kill_key(0, &no_inst), help_kill_key(0, &a));
    }

    /// 落盘的键名是前端 `Records.helpBattles` 一起认的契约（ADR-0218）。
    #[test]
    fn 联防兜怪的_json_键名() {
        use super::{RecHelpBattle, RecHelpKill, Records};
        let r = Records {
            help_battles: vec![RecHelpBattle {
                round: 4,
                pool: 7,
                escaped: 1,
                kills: vec![RecHelpKill { player: 4, count: 6 }],
            }],
            ..Default::default()
        };
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v["helpBattles"][0]["round"], 4);
        assert_eq!(v["helpBattles"][0]["pool"], 7);
        assert_eq!(v["helpBattles"][0]["escaped"], 1);
        assert_eq!(v["helpBattles"][0]["kills"][0]["player"], 4);
        assert_eq!(v["helpBattles"][0]["kills"][0]["count"], 6);
    }
}
