/**
 * 对局记录（ADR-0047）的**纯内核**：把 Rust 读到的 `Records` 收成界面直接能画的形状。
 *
 * 三件事全在这儿定，界面只管画：
 *   ① **谁排第一** —— 自己（`selfIndex`）永远第一，其余按序号；
 *   ② **id → 人话** —— 棋子（含自选位 DIY）由传入的 `ChessResolver` 查（ADR-0211：
 *      名字 / 干员 / 等阶 → 头像）、盟约 id 查 `autochess_bonds.json`（名字 / 字形）、
 *      策略 `band_*` 查 `autochess_bands.json`（名字 / 总生命 / 效果）、漏怪 id 查敌人图鉴（名字）；
 *   ③ **缺数据就说缺** —— 查不到的一律给 `null` / 原 id，绝不编一个名字出来
 *      （HUD 全线都是这个口径：宁可不画，不许假装）。
 *
 * 为什么不在这里攒历史：历史是**回合粒度**的，要跨「同一个对局的不同窗口」保持一致 ——
 * 那件事只能在推内存点读循环的 Rust 侧做（`memrounds.rs` 的 `RecBook`），前端只做投影。
 */
import type {
  LiveRounds,
  LiveSession,
  RecBandPoint,
  RecBond,
  RecBondLayer,
  RecChess,
  RecEscape,
  RecHelpBattle,
  RecItemUse,
  RecShopBuy,
  Records,
} from "./liveRounds";
import type { ChessResolver } from "./chessIdentity";
/** 一枚棋子的展示行 */
export interface RecChessView {
  id: string;
  /** 干员名（自选棋子没有干员名，退回棋子 id） */
  name: string;
  /** 干员 id：头像就是 `/avatar/<charId>.png`（`null` = 自选棋子，画「?」） */
  charId: string | null;
  /** 等阶 1~6 */
  tier: number;
  /**
   * 站位：**正数 = 场地格子（上阵）**，`0` = 没摆放，负数 = 整备区槽位（ADR-0107）。
   * 编码是游戏内部的网格坐标（`262152` = 行 4 列 8），界面只判符号，不显示数字。
   */
  pos: number;
  /** 朝向原值（`-1` = 没读到）；与 `pos` 同表同源，界面暂不翻译、不显示（ADR-0245） */
  direction: number;
  /** 这只棋子的站位读到了没有（`false` = 这一排分不出上阵 / 备战区，见 `splitChess`） */
  posKnown: boolean;
  /** 0 干员 / 1 装备 / 2 法术 */
  kind: number;
  /**
   * 是不是**道具**（装备 / 法术棋子，`chess_item_*`，数据在 `autochess_chesses.json` 的
   * `trapChesses` 里）。道具没有干员头像，界面画**道具图标 + 右下角阶数**。
   */
  item: boolean;
  /**
   * 是不是**精锐**（棋子数据的 `isGolden`，集齐 3 名同名干员合成的那一态）。
   * 用户 2026-11-29：「干员如果是精锐的，用金框显示」—— 只有干员画金框，道具本来就是金框。
   */
  golden: boolean;
  /**
   * **装在哪只干员身上**（Rust 读 `CharChess.equipSlots`）：`inst`；`0` = 没装（备战区）。
   * 道具才有意义，干员恒为 0。
   */
  carrier: number;
  /** 载体（那只干员）的名字；没装 / 查不到就是 null */
  carrierName: string | null;
  /** 实例 id（同一张卡的两只靠它区分；0 = 没读到） */
  inst: number;
}

/** 一条盟约的展示行 */
export interface RecBondView {
  id: string;
  name: string;
  /** HUD 图标台账里的键（`icon_<bondId>`；查不到就只写文字） */
  iconId: string | null;
  /**
   * **层数**（服务端 `AutoChessBattleChessBondInfo.stackCnt`）。
   *
   * `null` = 这一格没读到（老存档没有 `bondLayers` / 服务端状态对象没扫到）——
   * 界面写「层数没读到」，**不拿人数冒充**（ADR-0047 §3.3）。
   */
  layer: number | null;
  /** 本场临时层（`stackTmpCnt`；备战期 0，只在悬停里补一句） */
  layerTmp: number;
  /** **在场人数**（键名沿用 `stack`；层数看 `layer`） */
  stack: number;
  /** 人数是否达到该盟约的 `activeCount`（0/1） */
  chars: number;
  /**
   * **是否激活**（金色 / 排在最前）= `chars > 0`，**不是**客户端 `0x20` 那个布尔。
   *
   * 2026-12-02 用户报「聚合没达标却金色」后逐条核过：`0x1C`（`chars`）与服务端 `isActive`
   * 都 100% 等于「在场人数 ≥ `activeCount`」，而客户端 `0x20` 有 602/2330 条对不上。
   */
  active: boolean;
  /**
   * 这一行里**撑起这条盟约的干员名**（查 `CharChess.bondIds`；查不到就是空数组）。
   *
   * 用户 2026-12-02：「R2 根本没有独行干员，怎么激活了」—— 独行只要 1 人，卡片上只有一个数字，
   * 看不出是谁；悬停里把名字列出来（那一局是 1★ 的艾丝黛尔），有疑问当场就能对上。
   */
  members: string[];
}

/** 一回合的兜（ADR-0218）：实际兜 / 参与兜。 */
export interface RecCoverView {
  actual: number;
  part: number;
}

/**
 * 一回合的布阵 + 盟约（ADR-0047 §3.3 的「三行」就是按这几格画的）。
 *
 * 用户 2026-11-29：每回合分行显示 —— 第一行 `R#` / 策略（换了才画）/ 激活的盟约 / 商店等级，
 * 第二行布阵，第三行备战区。所以这里把 `chess`（全员）拆成 `field` / `bench` 两段，
 * 另外带上这一回合的商店等级（老存档没有 `shopLv` 就是 undefined，界面不画）。
 */
export interface RecRoundView {
  round: number;
  /** 这一回合全员（布阵 + 备战），悬停里报总数 / 名字用 */
  chess: RecChessView[];
  /** **布阵**：上阵的干员 + 装在它身上的道具，按「干员 → 它装的道具」排好 */
  field: RecChessView[];
  /** **备战区**：`pos <= 0` 的干员（`0` = 没摆放，负数 = 整备区槽位；连同他们身上的道具）+ 没装上的道具（见 `splitChess`） */
  bench: RecChessView[];
  bonds: RecBondView[];
  /** 这一回合的商店等级（Rust `RecRound.shopLv`；老存档没有 → undefined） */
  shopLv?: number;
  /** 这一回合第一次读到的生命（Rust `RecRound.hpStart`；老存档没有 → undefined） */
  hpStart?: number;
  /** 这一回合最后一次读到的生命（`hpEnd`；两者之差 = 这回合掉的血） */
  hpEnd?: number;
  /** 这一回合**掉了几点血**（Rust `RecRound.hpLost`，服务端按人按回合给；老存档没有） */
  hpLost?: number;
  /**
   * 这一回合的「兜」（ADR-0218）：实际兜 / 参与兜。
   *
   * `actual` = 该玩家在联防逐杀表里实际击杀的只数；`part` = 参与兜数量
   * （这一场联防的漏怪池 − 联防中再次漏掉的只数，记给**所有没漏的玩家**）。
   * 漏了的玩家、没发生联防的回合、老存档没有这一格 → `undefined`（界面显示 —）。
   */
  cover?: RecCoverView;
  /** 这一回合**实际战斗时长**（秒；Rust `RecRound.battleSecs`，老存档没有；ADR-0159） */
  battleSecs?: number;
  /** 这一回合**游戏内时长**（秒；Rust `RecRound.gameSecs`，老存档没有；ADR-0163） */
  gameSecs?: number;
}

/** 一条漏怪明细（**同回合同一种敌人已经合并**，`count` 是合并进来的只数）。 */
export interface RecEscapeView {
  round: number;
  enemy: string;
  /** 敌人名（图鉴里查不到就退回 id） */
  name: string;
  /** 召唤物 / 装置 */
  token: boolean;
  /** 同回合同名合并后的只数（1 = 只有这一只） */
  count: number;
  /** 只拿到数量的那几只（`337` 有计数、明细反查不到）—— 界面写「另有 N 只（未识别）」 */
  missing?: number;
  /** 这一只是**悬赏额外加来的**（`Records.bounties` 对得上）→ 界面标「悬赏」而不是「召唤」 */
  bounty?: boolean;
}

/** 一回合的自战漏怪：只数 + **每一只是什么**（Rust `RecSelfLeak`）。
 *
 * 用户 2026-12-01：「自战漏只有数量，没有明细，还不如之前」—— 现在每一条 `337` 正文里的
 * `enemyInstId` 都用同一回合「应出」的 `instIdList` 反查成敌人 id，画成和联防漏怪一样的行。
 */
export interface RecSelfLeakView {
  round: number;
  count: number;
  /** 明细（老存档没有这一格 → 空；`enemy` 空串 = 反查不到，只画「未识别」） */
  escapes: RecEscapeView[];
  /** 只有数量、没有明细的只数（`count` 减去明细合并后的总数；界面画「另有 N 只（未识别）」） */
  missing: number;
}

/**
 * 一条**一次性道具使用**（`Records.itemUses` 过滤 / 投影后的展示行；ADR-0225）。
 *
 * `Records.itemUses` 是 323 的原始装备使用（含非消耗型）；这里只留 `consume` 为真的道具。
 */
export interface RecItemUseView {
  round: number;
  item: string;
  /** 道具名（静态表查不到 = 原 id） */
  name: string;
  /** 道具图标键（`trapChesses.charId`；null = 不画） */
  icon: string | null;
  tier: number;
  /**
   * 目标干员名：**只有 博士投影 / 拟态物质 / 信标 / 随身身份牌** 显示（用户 2026-12-18）；
   * 其余道具 / 目标没解析到 = `null`。
   */
  targetName: string | null;
  /**
   * **驮兽储蓄罐**的金币增益（ADR-0225）：客户端 `shopCoin` 使用前后差在 1~6 → 数字；
   * 对不上 / 没读到 → `null`（界面写「金币未确认」）；别的道具 → `undefined`（不显示金币）。
   */
  coinGain?: number | null;
}

/**
 * 商店一个货位的展示行（`Records.shopRefreshes[].goods[]`，ADR-0232）。
 *
 * 名字 / 干员 / 等阶 / 是不是道具由 `ChessResolver.chessByIdent` 翻（数字 ident
 * 同时覆盖干员与 `trapChesses`）；`bought` 是同一 `(round, seq, slot)` 在 `shopBuys` 里有记录。
 */
export interface RecShopGoodView {
  slot: number;
  chess: number;
  name: string;
  charId: string | null;
  tier: number;
  item: boolean;
  price: number;
  frozen: boolean;
  bought: boolean;
}

/** 一次刷新的整版商店（`Records.shopRefreshes` 投影后，ADR-0232）。 */
export interface RecShopRefreshView {
  round: number;
  seq: number;
  level: number;
  coin: number;
  upgradePrice: number;
  refreshPrice: number;
  goodsType: number;
  freeRefreshCnt: number;
  specialRefresh: boolean;
  goods: RecShopGoodView[];
}

/** 一次成功买入的展示行（`Records.shopBuys` 投影后，ADR-0232）。 */
export interface RecShopBuyView {
  round: number;
  seq: number;
  slot: number;
  isSpecial: boolean;
  chess: number;
  name: string;
  charId: string | null;
  tier: number;
  item: boolean;
  price: number;
}

/** 一次卖出干员的展示行（`Records.shopSells` 投影后，ADR-0232）。 */
export interface RecShopSellView {
  round: number;
  seq: number;
  inst: number;
  chess: number;
  name: string;
  charId: string | null;
  tier: number;
  item: boolean;
  price: number;
}

/** 本机玩家的商店流水（`Records.shopRefreshes / shopBuys / shopSells` 的投影，ADR-0232）。 */
export interface RecShopView {
  refreshes: RecShopRefreshView[];
  buys: RecShopBuyView[];
  sells: RecShopSellView[];
}

/** 只有这 4 个一次性道具显示「这次的目标干员」（ADR-0225；按道具名认，普通 / 精锐同名）。 */
export const ITEM_USE_TARGET_NAMES: ReadonlySet<string> = new Set([
  "博士投影",
  "拟态物质",
  "信标",
  "随身身份牌",
]);

/** 驮兽储蓄罐：唯一显示「获得多少金币」的一次性道具（ADR-0225，按道具名认）。 */
export const COIN_GAIN_ITEM_NAME = "驮兽储蓄罐";

/**
 * 选卡落到的**非悬赏奖励**（ADR-0068）：R11 那种混合档不只有悬赏怪，还有别的奖励。
 *
 * 三族来源不同，界面上要能分开：
 *   · `equip` / `spell` = 装备 / 法术棋子（`chess_item_*`）→ 名字 + 阶数 + 客户端图标（`icon` 就是 `charId`）；
 *   · `buff` = 策略奖励（`allybuff_select_*`：列装 / 艾雅法拉的盟誓 / 伊比利亚驰援…）→ 名字 + 卡面正文；
 *   · `choice` = 只对上了**档位**（`hardbuff_select_1` = 战术决策），没有更细的奖励名。
 */
export interface RecPickReward {
  /** 原始 id（`chess_item_3_11_e_a` / `allybuff_select_1`） */
  key: string;
  /** 人话名字（装备名 / 卡名 / 档名） */
  name: string;
  /** 一句话（装备没有，策略奖励是卡面正文） */
  desc: string;
  kind: "equip" | "spell" | "buff" | "choice";
  /** 图标键：道具走 `HudIcon kind="item"`（值 = `trapChesses.charId`）；没有图标 = null */
  icon: string | null;
  /** 阶数（装备 / 法术；0 = 不画） */
  tier: number;
  /** 类型的中文（`装备` / `法术` / `策略奖励` / `档位`） */
  kindLabel: string;
}

/** 一条**选卡**（谁在悬赏档里选了哪张）—— 直接读出来的，不是反推。 */
export interface RecPickView {
  round: number;
  owner: number;
  /** 选中的卡 id（`enemyeffect_3_5_e`） */
  unitId: string;
  slot: number;
  /** 悬赏卡标题（`autochess_bounties.json` 的 `title`；对不上就是 null） */
  card: string | null;
  /** 那张卡要加的那只怪（对不上 = null；纯增益类卡没有） */
  enemyId: string | null;
  /** 那只怪的名字（没有 enemyId 就退回卡 id） */
  name: string;
  /** 非悬赏奖励（装备 / 法术 / 策略奖励 / 档位）；悬赏卡或查不到 = null */
  reward: RecPickReward | null;
  /**
   * 界面上**直接写的那一句**：敌人名 > 奖励名 > 悬赏卡标题 > 原始 id。
   *
   * 为什么要单列：R11 的选卡以前只有一个 `allybuff_select_1` 这种代号（用户 2026-12-02），
   * 现在能写成「列装」；装备还能画图标 + 阶数。
   */
  label: string;
}

/**
 * 这位玩家的**选卡流水**（用户 2026-11-27：「补上『谁选了第几张』的直接答案」）。
 *
 * 数据来源是机变阶段的 `playersQueue[].choice`（`{uidIndex, choice}`），
 * `choice` 换成卡 id 之后在这里对回悬赏表：`key → title / enemyId`；
 * 对不上悬赏表的再去 `rewardOf` 查**非悬赏奖励**（装备棋子 / 策略奖励，ADR-0068）。
 * 与「因悬赏多了什么怪」互补；后者 2026-12-10 起不再单独画（ADR-0155），
 * 纯增益类的选卡只有这一份。
 */
export function picksOfOwner(
  records: Records | null | undefined,
  owner: number,
  look?: {
    nameOf(id: string): string;
    cardOfKey(key: string): { title: string; enemyId: string | null } | null;
    /** 非悬赏奖励的查表口子（R11 的装备 / 策略奖励）；不传 = 只认悬赏表 */
    rewardOf?(key: string): RecPickReward | null;
  },
): RecPickView[] {
  const list = records?.picks ?? [];
  const out: RecPickView[] = [];
  for (const p of list) {
    if (p.owner !== owner) continue;
    const card = look?.cardOfKey(p.unitId) ?? null;
    const enemyId = card?.enemyId ?? null;
    // 悬赏卡有敌人名就用它；没有敌人（纯增益 / 不是悬赏档）再查非悬赏奖励
    const reward = enemyId ? null : look?.rewardOf?.(p.unitId) ?? null;
    out.push({
      round: p.round,
      owner: p.owner,
      unitId: p.unitId,
      slot: p.slot,
      card: card?.title ?? null,
      enemyId,
      name: enemyId ? look?.nameOf(enemyId) ?? enemyId : p.unitId,
      reward,
      label: enemyId ? look?.nameOf(enemyId) ?? enemyId : reward?.name ?? card?.title ?? p.unitId,
    });
  }
  return out.sort((a, b) => a.round - b.round || a.unitId.localeCompare(b.unitId));
}

/** 整局所有选卡（按回合升序）—— 这里不查表，只给原始 id（需要人话时用 `picksOfOwner`） */
export function pickOwnersOf(records: Records | null | undefined): RecPickView[] {
  const list = records?.picks ?? [];
  return list
    .map((p) => ({
      round: p.round,
      owner: p.owner,
      unitId: p.unitId,
      slot: p.slot,
      card: null as string | null,
      enemyId: null as string | null,
      name: p.unitId,
      reward: null as RecPickReward | null,
      label: p.unitId,
    }))
    .sort((a, b) => a.round - b.round || a.owner - b.owner || a.unitId.localeCompare(b.unitId));
}

/** 策略时间线的一项（`RecBandPoint` + 查表结果） */
export interface RecBandView {
  /** 从第几回合起是这个值 */
  round: number;
  /** **当前生效的策略 id**（`band_*`）：`skillId`（`aceffect_band_*`）指向哪条策略就是哪条 */
  band: string | null;
  /** 策略中文名（查 `autochess_bands.json`；查不到就是 null） */
  bandName: string | null;
  /** 当前指令 id（`PlayerSkillStatus.skillId`，实测就是 `aceffect_band_*`） */
  skill: string | null;
  /** 指令的展示名：能对上策略就用策略名，否则原样显示 id */
  skillLabel: string | null;
  /** 策略效果标题（`effectName`，如「电气化！」）—— 悬停里给 */
  effectName: string | null;
  /** 一句话（`歌利亚`），界面与悬停都用它 */
  label: string;
}

/** 一位玩家的整块记录（折叠卡片就是按它画的） */
export interface RecPlayerView {
  index: number;
  /** 是不是自己 */
  self: boolean;
  /** 标题：昵称，读不到就写「玩家 N」 */
  title: string;
  /**
   * **卡片头那一条**策略 id（`band_*`）/ 中文名 / 总生命 / 效果正文；没读到都是 null。
   *
   * **永远是初始策略**（玩家开局选的那条；追随者们就是它自己）：局中换成的策略只记在回合号
   * 旁边（`bandPoints` 的 `⇄`）与时间线里，不用最新生效策略替换卡头（用户 2026-11-29）。
   */
  band: string | null;
  bandName: string | null;
  bandHp: number | null;
  bandDesc: string | null;
  /**
   * **策略时间线**：第一项永远是开局策略本体（不画 `⇄`），之后是生效策略的变化点。
   * 整局没变过就只有一项。
   */
  bandPoints: RecBandView[];
  hp: number;
  shopLv: number;
  /** 当前这一拍的布阵 / 盟约 / 商店等级 */
  chess: RecChessView[];
  /** 当前这一拍的**布阵**（干员 + 装在身上的道具） */
  field: RecChessView[];
  /** 当前这一拍的**备战区**（没装上的道具） */
  bench: RecChessView[];
  bonds: RecBondView[];
  /** 每回合的布阵 / 盟约（按回合升序；含当前回合） */
  rounds: RecRoundView[];
  /** 这个人漏掉的怪（按回合升序） */
  escaped: RecEscapeView[];
  /** 漏了几只（= `escaped.length`，**不含按掉血补足的下界**） */
  leaks: number;
  /** **卡片上显示的漏怪数**：按掉血补足过（每回合漏一只扣 1 血，封顶 10） */
  leakShown: number;
  /** `true` = `leakShown` 是**下界**（有封顶回合，真实漏怪只会更多）→ 界面写 `N+` */
  leakTop: boolean;
  /** **有漏怪的回合数**（口径同 `leakShown`：记录数 / 掉血取大） */
  leakRounds: number;
  /** **自己作战**每回合漏掉的只数 + 明细（抓包 `337`；只有本机玩家有） */
  selfLeaks: RecSelfLeakView[];
  /** 自战漏掉的**总数**（`selfLeaks` 相加；0 = 没读到） */
  selfLeakTotal: number;
  /**
   * 本机玩家的**一次性道具使用**（ADR-0225）：`Records.itemUses` 过滤掉非消耗型后的行。
   *
   * 只有自己那张卡有：`undefined` = 这一格不存在（老存档 / 别的玩家），
   * `[]` = 有记录但这局没使用。
   */
  itemUses?: RecItemUseView[];
  /**
   * 本机玩家的**商店流水**（ADR-0232）：每次刷新整版货物 + 成功买入 + 卖出干员。
   *
   * 只有自己那张卡有：`undefined` = 这一格不存在（老存档 / 别的玩家）。
   */
  shop?: RecShopView;
  /** 这个人现在**还连着吗**（`undefined` = 老存档 / 没读到） */
  online?: boolean;
  /** 第一次看到这个人**掉线**的回合（没掉线 = `undefined`） */
  offlineAt?: number;
}

/**
 * id → 人话 的查表口子（界面把数据源塞进来，内核不碰 fetch）。
 * **不含棋子身份**：棋子的名字 / 干员 / 等阶 / 道具位走传入的 `ChessResolver`（ADR-0211）。
 */
export interface RecLook {
  /**
   * **这枚棋子属于哪些盟约**（`CharChess.bondIds`）。只用于悬停里写「谁撑起了这条盟约」；
   * 不给这个口子（验证脚本 / 老调用）时悬停只写人数，不编名字。
   */
  bondsOfChess?: (id: string) => readonly string[];
  bond: (id: string) => { name: string; iconId: string | null } | null;
  /**
   * **数字盟约 id → 字符串 bondId**（`autochess_bonds.json` 的 `identifier → bondId`）。
   *
   * 服务端那份层数表只有数字 id（`bondIdentifier`），界面要按 `yanShip` 这种键去对，
   * 所以由界面把这张索引塞进来（内核不碰 fetch）。查不到 → `null`，这一条层数就不画。
   */
  bondIdent: (ident: number) => string | null;
  band: (id: string) => { name: string; hp: number; desc: string } | null;
  /**
   * **效果 id → 策略**（`aceffect_band_*` → `band_*`）。
   *
   * `PlayerSkillStatus.skillId` 实测就是 `aceffect_band_*`：普通策略指向自己那条，
   * `band_random`（追随者们）每回合指向**别人**那条 —— 这就是「策略每回合换」的原始数据。
   *
   * 有一半的 `aceffect_band_*` 是**等级变体**（`溃心领域-4 级`、`重点监护-3 级`…），在
   * `autochess_band_effects.json` 里 `bandId` 是空的；查表侧要按**效果名**把它们对回策略本体
   * （用户 2026-11-29：「R12 显示的溃心领域是技能名，真实的策略名应该是妮芙」）。对不上的才
   * 退回效果名 / 裸 id（缺数据就说缺，不编名字）。
   */
  bandByEffect: (
    id: string,
  ) => { bandId: string; name: string; hp: number; desc: string; effectName: string | null } | null;
  enemy: (id: string) => string;
}

/** 没有记录的查表口子（验证脚本 / 空态用） */
export const EMPTY_LOOK: RecLook = {
  bond: () => null,
  bondIdent: () => null,
  band: () => null,
  bandByEffect: () => null,
  enemy: (id) => id,
};

/** `live.records`（没进对局 / 还没读到就是 null） */
export function recordsOf(live: LiveRounds | null): Records | null {
  const rec = live?.records;
  if (!rec || !Array.isArray(rec.players)) return null;
  return rec;
}

/**
 * 槽位类型的中文（`RecChess.kind`：0 干员 / 1 装备 / 2 法术）。
 * 装备与法术都算**道具**（`chess_item_*`），只是挂在不同的槽位上。
 */
export function chessKindLabel(kind: number): string {
  return kind === 1 ? "装备" : kind === 2 ? "法术" : "干员";
}

/**
 * 「自己」的序号：`Records.selfIndex` 优先，退回 `SceneGameData.selfIndex`（准备阶段就有），
 * 都没有就是 0（= 排不出本人，按序号排）。
 */
export function selfIndexOf(records: Records | null, live: LiveRounds | null): number {
  const a = records?.selfIndex ?? 0;
  if (a > 0) return a;
  const b = live?.scene?.selfIndex ?? 0;
  return b > 0 ? b : 0;
}

/**
 * 一枚棋子 → 展示行。`owner` 是这位玩家的序号：自选（DIY）棋子的真实干员按玩家查
 * （`ChessResolver.chessById(id, owner)`，ADR-0115 / ADR-0211）。
 */
function chessView(c: RecChess, resolver: ChessResolver, owner: number): RecChessView {
  const hit = resolver.chessById(c.id, owner);
  return {
    id: c.id,
    name: hit.name || c.id,
    charId: hit.charId ?? null,
    tier: hit.tier ?? 0,
    pos: c.pos,
    direction: c.direction ?? -1,
    posKnown: c.posKnown === true,
    kind: c.kind,
    // 道具的判据以**内存的槽位**为准（1 装备 / 2 法术），数据表只用来兜底：
    // 数据里 `trapChesses` 全是 EQUIP，光看 `itemType` 分不出法术。
    item: hit.item || c.kind === 1 || c.kind === 2,
    golden: hit.golden ?? false,
    carrier: c.carrier ?? 0,
    carrierName: c.carrierId ? resolver.chessById(c.carrierId, owner).name || c.carrierId : null,
    inst: c.inst,
  };
}

/**
 * 一排棋子 → **布阵 / 备战区**两段（ADR-0047 §3.3 的「第二行 / 第三行」）。
 *
 * 判据（ADR-0107）：**站位**。`pos > 0` 的干员上阵（正数 = 场地格子），`0`（没摆放）与负数
 * （整备区槽位）算备战区；站位表里没有他的也算备战区。道具跟着**载体**走 —— 装在谁身上就画在谁那一排
 * （载体在备战区时装备也跟着过去），没装上的道具本来就在备战区。
 *
 * 站位读不到时（老存档没有 `posKnown`、或这一拍 `chessPositionInfos` 没读成）**退回老口径**：
 * 干员全画在布阵，只有没装上的道具算备战区。宁可少画一段，也不拿 `inst` 顺序冒充上阵顺序。
 */
export function splitChess(list: readonly RecChessView[]): {
  field: RecChessView[];
  bench: RecChessView[];
} {
  const ops = list.filter((c) => c.kind === 0);
  /** 这一排有没有站位：只要有一只干员读到，就按站位分（一只都没有 = 读不到） */
  const placed = ops.some((o) => o.posKnown);
  /** 这名干员上没上场（站位读不到时一律 `true` = 画在布阵里） */
  const onField = new Map<number, boolean>();
  for (const op of ops) onField.set(op.inst, !placed || (op.posKnown && op.pos > 0));
  const field: RecChessView[] = [];
  const bench: RecChessView[] = [];
  for (const c of list) {
    if (c.kind === 0) {
      (onField.get(c.inst) ? field : bench).push(c);
      continue;
    }
    const carried = c.carrier > 0 && onField.get(c.carrier) === true;
    (carried ? field : bench).push(c);
  }
  return { field: orderChess(field), bench: orderChess(bench) };
}

/**
 * 一排棋子的**展示顺序**：干员 → 紧跟它的装备 / 法术 → 其余（备战区）。
 *
 * 为什么要重排：装备装在谁身上是**数据里就有的**（`CharChess.equipSlots`），
 * 平铺一排看不出归属；装上的紧跟在干员后面、没装的落在行尾，一眼能分出
 * 「这件已经上了」和「这件还躺在备战区」。
 */
export function orderChess(list: readonly RecChessView[]): RecChessView[] {
  const ops = list.filter((c) => c.kind === 0);
  const rest = list.filter((c) => c.kind !== 0);
  const byCarrier = new Map<number, RecChessView[]>();
  const idle: RecChessView[] = [];
  const opInsts = new Set(ops.map((o) => o.inst));
  for (const it of rest) {
    if (it.carrier > 0 && opInsts.has(it.carrier)) {
      const slot = byCarrier.get(it.carrier);
      if (slot) slot.push(it);
      else byCarrier.set(it.carrier, [it]);
    } else {
      idle.push(it);
    }
  }
  const out: RecChessView[] = [];
  for (const op of ops) {
    out.push(op);
    const items = byCarrier.get(op.inst);
    if (items) out.push(...items);
  }
  out.push(...idle);
  return out;
}

/**
 * 每名干员能装几件装备：默认 **2**，个别棋子不同（用户 2026-12-06：「特例：棋子『大丑』有 6 个
 * 装备栏」）。「大丑」= `char_618_acrbot`（「暴躁铁皮」那只，`chess_char_5_22_a/b`）。
 *
 * 这是**游戏规则**，客户端数据里没有槽位数这一个字段（`autochess_chesses.json` 只给
 * `equipLevel` / `equipSlots` 的读数，不给容量），所以按干员 id 列表管，加一条就是加一行。
 */
export const EQUIP_SLOTS_BY_CHAR: Readonly<Record<string, number>> = { char_618_acrbot: 6 };

/** 这名干员画几个装备栏（至少 2；查不到 → 2） */
export function equipSlotsOf(charId: string | null | undefined): number {
  return (charId ? EQUIP_SLOTS_BY_CHAR[charId] : 0) || 2;
}

/**
 * 布阵那一排 → **「干员 + 它身上的装备」**分组（用户 2026-12-06：「每个棋子有两个装备栏，
 * 放在头像下方」）。
 *
 * 干员下面画 `slots` 个格子（`equipSlotsOf`，实际装了几件多了就把格子补到那么多，绝不丢道具）；
 * 没装上的道具留在 `idle`，由调用方按原来的平铺小格画在「备战区」。
 */
export function fieldGroupsOf(field: readonly RecChessView[]): {
  units: { op: RecChessView; items: RecChessView[]; slots: number }[];
  idle: RecChessView[];
} {
  const ops = field.filter((c) => c.kind === 0);
  const opInsts = new Set(ops.map((o) => o.inst));
  const byCarrier = new Map<number, RecChessView[]>();
  const idle: RecChessView[] = [];
  for (const it of field) {
    if (it.kind === 0) continue;
    if (it.carrier > 0 && opInsts.has(it.carrier)) {
      const arr = byCarrier.get(it.carrier);
      if (arr) arr.push(it);
      else byCarrier.set(it.carrier, [it]);
    } else {
      idle.push(it);
    }
  }
  return {
    units: ops.map((op) => {
      const items = byCarrier.get(op.inst) ?? [];
      // 真装了 3 件（规则外的存档 / 数据异常）时格子跟着长，别把道具藏掉
      return { op, items, slots: Math.max(equipSlotsOf(op.charId), items.length) };
    }),
    idle,
  };
}

/**
 * 盟约标签的**展示顺序**：**激活的始终在前**，两段内部再按**层数从高到低**（用户 2026-12-06：
 * 「不，激活的始终在未激活的前，然后再层数降序」）。
 *
 * 排序三级：① 激活在前（`RecBondView.active`）；② 同一段内层数降序
 * （`null` = 没读到，排在有数的后面 —— 「不知道」不冒充「0 层」）；③ 再按 id 稳定，
 * 免得同层同态的两条同一屏里来回换位。
 *
 * 「激活」= **在场人数达到该盟约的 `activeCount`**，也就是客户端 `0x1C`（`RecBond.chars`，
 * 界面上的亮色 `met`）。这个布尔是游戏自己算的：和 `autochess_bonds.json` 的
 * `activeConditionTemplate` 逐条对过 100% 一致（含 `count_threshold_downward` 的「独行 1 人」）。
 * 客户端 `0x20` 在 11-24 构建里是**持久层数**（`stackPersistCnt`），不是激活布尔（ADR-0151 §3）。
 *
 * 层数每回合会涨，所以同一段内不同回合行的先后会变 —— 这是按层数排的必然结果，
 * 换来的是「这会儿谁叠得最高」一眼看得见。
 */
export function orderBonds(list: RecBondView[]): RecBondView[] {
  /** 没读到层数的排在所有有数的后面 */
  const layerRank = (v: RecBondView) => (v.layer === null ? -1 : v.layer);
  return [...list].sort(
    (a, b) =>
      Number(b.active) - Number(a.active) ||
      layerRank(b) - layerRank(a) ||
      a.id.localeCompare(b.id),
  );
}

/** 一排盟约 → 展示行（已经按「激活在前」排好）。 */
function bondViewsOf(
  list: readonly RecBond[],
  look: RecLook,
  layers: Map<string, RecBondLayer> | undefined,
  chess: readonly RecChessView[] = [],
): RecBondView[] {
  const members = membersByBond(chess, look);
  return orderBonds(
    list.map((b) => bondView(b, look, layers?.get(b.id) ?? null, members.get(b.id) ?? [])),
  );
}

/**
 * 这一行棋子里**属于各条盟约**的干员名（`bondId → [名字…]`）。
 *
 * 只用来在悬停里回答「这条盟约凭什么激活」：独行（`soloShip`）只要 1 人，界面只画一个金黄色数字，
 * 看不出是谁撑起来的（用户 2026-12-02：「R2 根本没有独行干员，怎么激活了」—— 那一局撑起来的是
 * 1★ 的艾丝黛尔）。同一枚棋子只算一次；查不到 `bondIds` 的口子（老调用 / 验证脚本）返回空表，
 * 悬停就只写人数，不编名字。
 */
export function membersByBond(
  chess: readonly RecChessView[],
  look: RecLook,
): Map<string, string[]> {
  const out = new Map<string, string[]>();
  const bondsOf = look.bondsOfChess;
  if (!bondsOf) return out;
  for (const c of chess) {
    // 道具没有盟约归属（`chess_item_*` 的 `bondIds` 是空的），顺手跳过
    if (c.item) continue;
    for (const bid of bondsOf(c.id)) {
      const names = out.get(bid);
      if (!names) out.set(bid, [c.name]);
      else if (!names.includes(c.name)) names.push(c.name);
    }
  }
  return out;
}

/**
 * 一条盟约 → 展示行。
 *
 * **激活（金色）= 在场人数达到 `activeCount`**，取客户端 `0x1C`（`RecBond.chars`）——
 * 这是游戏自己算的达标布尔，和 `autochess_bonds.json` 的 `activeConditionTemplate` / `activeCount`
 * 逐条对过 **100% 一致**（2330 条，含 `count_threshold_downward`：独行 1 人才算激活、2 人失效）。
 *
 * 客户端 `0x20` 在 11-24 构建里是**持久层数**（`stackPersistCnt`），不再是激活布尔（ADR-0151 §3）；
 * 服务端 `Records.bondLayers[].active` 与它同一套达标口径，但 `bondLayers` 老存档 / 没扫到时没有，
 * 客户端 `chars` 每拍都在，所以统一用 `chars`。
 */
function bondView(
  b: RecBond,
  look: RecLook,
  layer: RecBondLayer | null = null,
  members: string[] = [],
): RecBondView {
  const hit = look.bond(b.id);
  return {
    id: b.id,
    name: hit?.name || b.id,
    iconId: hit?.iconId ?? null,
    // 层数来自服务端那一份（`Records.bondLayers`）；没读到就是 null，界面不拿人数顶替
    layer: layer ? layer.layer : null,
    layerTmp: layer?.tmp ?? 0,
    stack: b.stack,
    chars: b.chars,
    // 激活看「人数达标」（`chars`），不拿客户端的 `0x20` 布尔
    active: b.chars > 0,
    members,
  };
}

function escapeView(e: RecEscape, look: RecLook): RecEscapeView {
  const name = look.enemy(e.enemy);
  return { round: e.round, enemy: e.enemy, name: name || e.enemy, token: e.token, count: 1 };
}

/**
 * **同回合、同一种敌人合并成一行**（用户 2026-12-01：「同回合相同名称的敌人合并一下，简洁一点」）。
 *
 * 键 = `(回合, 敌人 id, 召唤标记)`：召唤标记参与分组，是因为界面上它带「召唤」标签，
 * 普通怪和召唤物分开写才不会误读；合并后一行就是「`R8` 大君之赐 `×4` 召唤」。
 * **保持首次出现的顺序**（`escaped` 已按回合排好），数量变了不重排 —— 行位置稳定，看着不跳。
 *
 * ⚠️ 合并只影响**明细行**：总数（卡片上「漏 N 只」）用的是合并前的条数，别拿 `length` 当总数。
 */
export function groupEscapes(list: RecEscapeView[]): RecEscapeView[] {
  const out: RecEscapeView[] = [];
  const at = new Map<string, RecEscapeView>();
  for (const e of list) {
    const key = `${e.round}|${e.enemy}|${e.token ? 1 : 0}`;
    const hit = at.get(key);
    if (hit) {
      hit.count += 1;
      continue;
    }
    const row: RecEscapeView = { ...e, count: 1 };
    at.set(key, row);
    out.push(row);
  }
  return out;
}

/**
 * 把「自战漏（`337`）」和「联防漏怪」两份明细合成一张表（用户 2026-12-10：自战漏和漏怪合并）。
 *
 * 同一 `(回合, 敌人)` 只留一行，`count` 取两份里**大的那个** —— 同一只怪在两份来源里各记一次，
 * 不能相加；召唤标记取「或」（任一份说是召唤物就标）。没有名字的召唤物按 `(回合, token)` 分开
 * （不然会把不同的召唤物并成一只）。`missing` 行（只有数量、没有明细）原样保留。
 */
export function mergeLeakRows(help: RecEscapeView[], self: RecEscapeView[]): RecEscapeView[] {
  type Bucket = { row: RecEscapeView; help: [number, number]; self: [number, number] };
  const map = new Map<string, Bucket>();
  const keyOf = (e: RecEscapeView) =>
    e.enemy ? `${e.round}|${e.enemy}` : `${e.round}||${e.token ? 1 : 0}`;
  const take = (e: RecEscapeView, from: "help" | "self") => {
    const k = keyOf(e);
    let hit = map.get(k);
    if (!hit) {
      hit = { row: { ...e, count: 0, missing: undefined }, help: [0, 0], self: [0, 0] };
      map.set(k, hit);
    }
    hit[from][e.token ? 1 : 0] += e.count;
    hit.row.token = hit.row.token || e.token;
    if (!hit.row.enemy && e.enemy) {
      hit.row.enemy = e.enemy;
      hit.row.name = e.name;
    }
    if (e.missing) hit.row.missing = (hit.row.missing ?? 0) + e.missing;
  };
  for (const e of help) take(e, "help");
  for (const e of self) take(e, "self");
  return [...map.values()]
    .map(({ row, help, self }) => ({
      ...row,
      // 同一 `(回合, 敌人)`：若两份来源 / 两个 token 变体各记了一次，只算一次（取最大）；
      // 同一 token 下记了两次（真的漏了两只）才按 2 算。
      count: Math.max(...help, ...self) || 1,
    }))
    .sort((a, b) => a.round - b.round || (a.enemy || "~").localeCompare(b.enemy || "~"));
}

/** 界面上的漏怪数：**按掉血补足**后的数 + 它是不是下界。 */
export interface RecLeakCount {
  shown: number;
  /** `true` = 有封顶回合，真实只数只会更多（界面写 `N+`） */
  top: boolean;
  /** **有漏怪的回合数**（`max(记录数, 掉血) > 0` 的回合） */
  rounds: number;
}

/**
 * 把「记录到的漏怪」按**掉血**补足成界面上的数（用户 2026-12-01）。
 *
 * 规则（用户定）：漏一只扣 1 点生命，**每回合最多扣 10 点**。所以某一回合掉血 `lost`
 * 而记录到的漏怪 `rec` 比它少时，说明还有 `lost - rec` 只没记到 —— 明细拿不到，但**数量必须算**；
 * `lost >= 10` 的回合是**封顶**，真实只数不确定，这时整个数是**下界**（界面写 `N+`）。
 *
 * ⚠️ **`rec > lost` 是正常的**（用户 2026-12-02）：联防时漏的怪可以被队友击杀，**击杀就不扣血**。
 * 所以「联防流水比掉血多」不是数据错，差额就是被清掉的那些 —— 这时按记录数（它们真的漏了）。
 *
 * `recByRound` 用哪一份看口径：**自己 = 抓包 `337` 的自战漏，别人 = 联防流水**。
 * 例（2026-12-01 23:37 那局）：P1 联防流水只记到 4 只，R12 掉 10 血 → 显示 `14+`。
 */
export function leakCountOf(
  recByRound: Map<number, number>,
  lostByRound: Map<number, number>,
): RecLeakCount {
  const rounds = new Set<number>([...recByRound.keys(), ...lostByRound.keys()]);
  let shown = 0;
  let top = false;
  let n = 0;
  for (const r of rounds) {
    const rec = recByRound.get(r) ?? 0;
    const lost = lostByRound.get(r) ?? 0;
    const one = Math.max(rec, lost);
    shown += one;
    if (one > 0) n += 1;
    // 封顶那一回合：记录数没超过上限 → 真实只数未知，只能是下界
    if (lost >= 10 && rec <= lost) top = true;
  }
  return { shown, top, rounds: n };
}

/**
 * 记录页回合表「漏」格的显示（ADR-0218）：`漏(-掉血)`；没掉血就省掉括号。
 * 两个都没有画 —。`leak` 传的是 `recLeakOfRound`（已按掉血补足）。
 */
export function leakCellText(leak: number, lost?: number): string {
  if (!leak && !lost) return "—";
  return `${leak || 0}${lost ? `(-${lost})` : ""}`;
}

/** 记录页回合表「兜」格的显示（ADR-0218）：`实际兜(参与兜)`；没有这一场联防 → —。 */
export function coverCellText(cover?: RecCoverView): string {
  return cover ? `${cover.actual}(${cover.part})` : "—";
}

/**
 * 策略 / 指令的变化点 → 界面行（`RecBandPoint`）。
 *
 * **生效策略** = `skillId` 指向的那条策略（`aceffect_band_*` → `band_*`），没有 `skillId` 时用
 * `band`（开局策略）。这一步是 2026-11-28 实机定下来的：
 *
 * | 玩家 | `band` | `skillId`（逐回合） | 生效策略 |
 * | --- | --- | --- | --- |
 * | 普通玩家 | `band_sarkazb` | 一直是 `aceffect_band_7` | 歌利亚（不变） |
 * | 追随者们 | `band_random` | `_86 / _97 / _90 / _99 / _22 / _72` | 布丁 / 铃兰 / 苏苏洛 / 缪尔赛思 / 阿米娅 / 追随者们 |
 * | 普通玩家**被道具换掉策略** | `band_sarkazb` | 变的一回合起指向新那条 | 歌利亚 → 布丁（**照样要记一条**） |
 *
 * 所以「策略换没换」要看**生效策略**，而不是 `band`：每回合都有 `skillId`，而它**只在自己那条
 * 策略生效时**才等于 `band` 的效果 —— 按 `band` 比会把「`skillId` 一直指向自己那条」误报成
 * 每回合都变；按生效策略比，任何**真的换了**（追随者们的每回合、道具换掉的某回合）都会留一条，
 * 没换的一律合并（用户 2026-11-28：「普通玩家不一定整局一条，有可能会因为游戏道具合法的变成
 * 另一个」）。
 *
 * **时间线第一项永远是初始策略本体**（`chosen`），不是第一个生效结果：以前拿第一个生效结果当
 * 初始策略，追随者们的 R1 就被吞掉了 —— 时间线从「夕」开始、R1 行没有 `⇄`。现在 R1 的复制
 * 结果是一条**变化点**（`⇄ 夕`），时间线读作「追随者们 → R1 夕 → R2 华法琳 → …」。
 */
function bandPointsOf(
  points: RecBandPoint[] | undefined,
  chosen: string | null | undefined,
  look: RecLook,
): RecBandView[] {
  const out: RecBandView[] = [];
  // 第一项 = 初始策略本体（不画 ⇄）：时间线必须有起点，否则「从谁变成谁」说不清
  if (chosen) {
    const chosenHit = look.band(chosen);
    out.push({
      round: points?.[0]?.round ?? 0,
      band: chosen,
      bandName: chosenHit?.name ?? null,
      skill: null,
      skillLabel: null,
      effectName: null,
      label: chosenHit?.name ?? chosen,
    });
  }
  let lastBand: string | null = chosen ?? null;
  for (const b of points ?? []) {
    const eff = b.skill ? look.bandByEffect(b.skill) : null;
    // `skillId` 有值但**表里查不到**（效果表里没有这个 id，或等级变体撞名没对上策略）：
    // **不能退回开局策略**冒充「策略没变」，只能把原始 id 摆出来。
    // 等级变体（`aceffect_band_110` 溃心领域-4 级）不算这一类 —— 查表侧已经把它对回妮芙了。
    const unknownSkill = !!b.skill && !eff;
    const bandId = eff?.bandId ?? (unknownSkill ? b.skill : b.band);
    // 查不到的组合（有 skill 但表里没有）**不许**拿 `band` 顶替 —— 否则会显示成「策略没变」
    const hit = eff ?? (unknownSkill ? null : b.band ? look.band(b.band) : null);
    if (!bandId || bandId === lastBand) continue;
    lastBand = bandId;
    const bandName = hit?.name ?? null;
    const skillLabel = eff?.name ?? b.skill;
    out.push({
      round: b.round,
      band: bandId,
      bandName,
      skill: b.skill,
      skillLabel,
      effectName: eff?.effectName ?? null,
      label: bandName ?? bandId,
    });
  }
  return out;
}

/**
 * 策略时间线的一句话（**整局没变过就是空串**，界面只在变化过时才画）。
 *
 * 例：`“追随者们” → R1 夕 → R2 华法琳`；普通玩家没换过就是空串，被道具换过是 `鸭爵 → R15 陈`。
 */
export function bandTrailOf(points: RecBandView[]): string {
  if (points.length <= 1) return "";
  return points
    .map((p, i) => (i === 0 ? p.label : `R${p.round} ${p.label}`))
    .join(" → ");
}

/**
 * 某一回合行要不要标「策略 / 指令（这一回合换的）」：只在**变化点**且不是第一项时给。
 *
 * 用来自证「追随者们每回合换指令」「道具换了策略」—— 静态的初始策略不重复画。
 * 一回合可能有两个点（开局策略本体 + 同一回合就复制出来的结果），取**这一回合最后一个**：
 * 追随者们的 R1 因此能标出 `⇄ 夕`（用户 2026-11-29）。
 */
export function bandAtRoundOf(view: RecPlayerView, round: number): RecBandView | null {
  if (!round) return null;
  let idx = -1;
  for (let i = 0; i < view.bandPoints.length; i++) {
    if (view.bandPoints[i].round === round) idx = i;
  }
  return idx > 0 ? view.bandPoints[idx] : null;
}

/**
 * 商店流水的投影（ADR-0232）：`Records.shopRefreshes / shopBuys / shopSells` → 界面行。
 *
 * 名字 / 干员 / 等阶 / 是否道具走 `ChessResolver.chessByIdent`（数字 ident 同时覆盖干员与
 * `trapChesses`）；查不到照 `#ident` 原样写，不编名字。`bought` 标在这一版商店里同槽位
 * 有成功买入的那一格。三格都没有（老存档）→ `undefined`；新局即使为空也返回三份空表。
 */
export function shopViewOf(
  records: Records | null,
  resolver: ChessResolver,
  owner: number,
): RecShopView | undefined {
  if (!records) return undefined;
  const rawRefreshes = records.shopRefreshes;
  const rawBuys = records.shopBuys;
  const rawSells = records.shopSells;
  if (!Array.isArray(rawRefreshes) && !Array.isArray(rawBuys) && !Array.isArray(rawSells)) {
    return undefined;
  }
  const ident = (chess: number) => {
    const c = resolver.chessByIdent(chess, owner);
    return { name: c.name, charId: c.charId, tier: c.tier, item: c.item };
  };
  const buySrc: RecShopBuy[] = Array.isArray(rawBuys) ? rawBuys : [];
  const bought = new Set(buySrc.map((b) => `${b.round}|${b.seq}|${b.slot}`));
  const refreshes: RecShopRefreshView[] = (Array.isArray(rawRefreshes) ? rawRefreshes : [])
    .slice()
    .sort((a, b) => a.round - b.round || a.seq - b.seq)
    .map((r) => {
      const goods: RecShopGoodView[] = (r.goods ?? [])
        .map((g) => ({
          slot: g.slot,
          chess: g.chess,
          ...ident(g.chess),
          price: g.price,
          frozen: g.frozen,
          bought: bought.has(`${r.round}|${r.seq}|${g.slot}`),
        }))
        // **装备 / 法术在前，干员在后**（用户 2026-12-20）；同组保持原来的槽位顺序。
        .sort((a, b) => (a.item === b.item ? a.slot - b.slot : a.item ? -1 : 1));
      return {
        round: r.round,
        seq: r.seq,
        level: r.level,
        coin: r.coin,
        upgradePrice: r.upgradePrice,
        refreshPrice: r.refreshPrice,
        goodsType: r.goodsType,
        freeRefreshCnt: r.freeRefreshCnt,
        specialRefresh: r.specialRefresh,
        goods,
      };
    });
  const buys: RecShopBuyView[] = buySrc
    .slice()
    .sort((a, b) => a.round - b.round || a.seq - b.seq)
    .map((b) => ({
      round: b.round,
      seq: b.seq,
      slot: b.slot,
      isSpecial: b.isSpecial,
      chess: b.chess,
      ...ident(b.chess),
      price: b.price,
    }));
  const sells: RecShopSellView[] = (Array.isArray(rawSells) ? rawSells : [])
    .slice()
    .sort((a, b) => a.round - b.round || a.seq - b.seq)
    .map((s) => ({
      round: s.round,
      seq: s.seq,
      inst: s.inst,
      chess: s.chess,
      ...ident(s.chess),
      price: s.price,
    }));
  return { refreshes, buys, sells };
}

/**
 * 4 位玩家 → 界面行（**自己第一**，其余按序号升序）。
 *
 * 只保留「真读到东西」的玩家：`players` 里没有布阵 / 盟约 / 漏怪、也没有生命金币的，
 * 说明这一份是空壳（服务端还没同步到），画出来是一排 0 的假卡片。
 */
export function playerViewsOf(
  records: Records | null,
  /** 棋子身份（静态表 + 每玩家 DIY）：按 `p.index` 解析（ADR-0115 / ADR-0211） */
  resolver: ChessResolver,
  look: RecLook = EMPTY_LOOK,
  selfIndex = 0,
): RecPlayerView[] {
  if (!records) return [];
  const self = selfIndex > 0 ? selfIndex : records.selfIndex;
  // 每位玩家每回合的显示漏怪数（= 回合表「漏」格的第一个 #）—— 兜的「是否漏了」与
  // 池子缺失时的兜底都靠它。
  const perPlayerRoundLeaks = new Map<number, Map<number, number>>();
  const rows = records.players
    .filter((p) => p.index > 0)
    .map<RecPlayerView>((p) => {
      const escaped = [...p.escaped].sort((a, b) => a.round - b.round);
      const bandPoints = bandPointsOf(p.bands, p.band, look);
      // **卡片头永远是初始策略**（开局选的那条；追随者们就是它自己）。局中换成的策略只记在
      // 回合号旁的 `⇄` 与时间线里 —— 不再用「最新生效策略」替换卡头（用户 2026-11-29）。
      // `p.band` 读不到时才退回时间线里最后一个已知策略（缺数据也不编）。
      const latest = bandPoints[bandPoints.length - 1] ?? null;
      const headerBandId = p.band ?? latest?.band ?? null;
      const headerHit = headerBandId ? look.band(headerBandId) : null;
      const nowChess = orderChess(p.chess.map((c) => chessView(c, resolver, p.index)));
      const nowSplit = splitChess(nowChess);
      // 掉线后的回合行不画：Rust 侧已经不再把**冻结的旧布阵**写进新回合（P2 第 9 回合退 →
      // 卡停在 R9）；这里再兜一层（老存档 / 边界情况）：离线的人只留掉线那一回合及之前，
      // 空布阵行整行不要（P4 开局就退：全程 0 枚布阵、每回合一条冻结空行，纯噪声）。
      const offlineAt = typeof p.offlineAt === "number" && p.offlineAt > 0 ? p.offlineAt : undefined;
      const offlineNow = p.online === false;
      // **盟约层数**（服务端那份，`Records.bondLayers`）：先按回合收成 `bondId → 层数`。
      // 数字 id 要经 `look.bondIdent()` 翻成 `yanShip` 这种字符串；查不到就这一条不画层数。
      const layersByRound = new Map<number, Map<string, RecBondLayer>>();
      for (const l of records.bondLayers ?? []) {
        if (l.owner !== p.index) continue;
        const bid = look.bondIdent(l.ident);
        if (!bid) continue;
        let m = layersByRound.get(l.round);
        if (!m) {
          m = new Map<string, RecBondLayer>();
          layersByRound.set(l.round, m);
        }
        m.set(bid, l);
      }
      const roundViews: RecRoundView[] = [...p.rounds]
        .sort((a, b) => a.round - b.round)
        .filter((r) => {
          if (!offlineNow) return true;
          if (offlineAt !== undefined && r.round > offlineAt) return false;
          return r.chess.length > 0;
        })
        .map((r) => {
          const all = orderChess(r.chess.map((c) => chessView(c, resolver, p.index)));
          const { field, bench } = splitChess(all);
          return {
            round: r.round,
            chess: all,
            field,
            bench,
            bonds: bondViewsOf(r.bonds, look, layersByRound.get(r.round), all),
            // 老存档没有 `shopLv` → undefined，界面不画（不拿最终值冒充每回合）；
            // 0 = 这一拍没读到（商店等级从 1 起），也不画 —— 不把「未读到」写成 0 级商店
            shopLv: typeof r.shopLv === "number" && r.shopLv > 0 ? r.shopLv : undefined,
            // 生命首末（用户 2026-12-01：「全员掉血的回合明细」）：老存档没有 → undefined
            hpStart: typeof r.hpStart === "number" && r.hpStart > 0 ? r.hpStart : undefined,
            hpEnd: typeof r.hpEnd === "number" && r.hpEnd >= 0 ? r.hpEnd : undefined,
            // 掉血 = 生命首末相减（老存档里的 `hpLost` 是「服务端表晚一拍」的旧口径，会错一回合，
            // 所以只要首末都在就按首末算；见 ADR-0047 §8.1）
            hpLost:
              typeof r.hpStart === "number" && typeof r.hpEnd === "number" && r.hpStart >= r.hpEnd
                ? r.hpStart - r.hpEnd
                : typeof r.hpLost === "number" && r.hpLost >= 0
                  ? r.hpLost
                  : undefined,
            // 实际战斗时长（ADR-0159）：老存档没有 → undefined，不画
            battleSecs:
              typeof r.battleSecs === "number" && r.battleSecs > 0 ? r.battleSecs : undefined,
            // 游戏内时长（ADR-0163）：DPS 分母；老存档没有 → 退回真实时长
            gameSecs:
              typeof r.gameSecs === "number" && r.gameSecs > 0 ? r.gameSecs : undefined,
          };
        });
      // 「现在」这一拍没有自己的回合号：层数取**最新那一回合**的那份（回合只增，最新就是当前）；
      // 连回合历史都没有（刚进对局）时退到层数表里最大的回合号
      const nowRound = roundViews.length
        ? roundViews[roundViews.length - 1].round
        : Math.max(0, ...layersByRound.keys());
      // **漏怪数按掉血补足**（用户 2026-12-01）：每回合漏一只扣 1 血、封顶 10，所以
      // 「掉血比记录到的漏怪多」的那些回合还有没记到的，数量按掉血补上（明细拿不到）。
      const lostByRound = new Map<number, number>();
      for (const r of roundViews) {
        if (r.hpLost) {
          lostByRound.set(r.round, Math.max(lostByRound.get(r.round) ?? 0, r.hpLost));
        }
      }
      const selfByRound = new Map<number, number>();
      for (const s of p.selfLeaks ?? []) {
        selfByRound.set(s.round, Math.max(s.count, (s.escapes ?? []).length));
      }
      // **自战漏 + 漏怪合成一张表**（用户 2026-12-10）：同一 (回合, 敌人) 只留一行，
      // 只数取两份里大的（同一只怪在两份来源里各记一次，不能相加）。
      const helpRows = escaped.map((e) => escapeView(e, look));
      const selfRows: RecEscapeView[] = [];
      const selfMissing: RecEscapeView[] = [];
      for (const s of p.selfLeaks ?? []) {
        const list = s.escapes ?? [];
        for (const e of list) {
          selfRows.push(
            escapeView({ round: s.round, owner: p.index, enemy: e.enemy, token: e.token }, look),
          );
        }
        // 只拿到数量的那几只：单独一行「另有 N 只（未识别）」
        const miss = Math.max(0, s.count - list.length);
        if (miss > 0) {
          selfMissing.push({ round: s.round, enemy: "", name: "", token: false, count: 0, missing: miss });
        }
      }
      const mergedRows = mergeLeakRows([...helpRows, ...selfMissing], selfRows);
      // 逐回合的明细数（合并后；`missing` 行按它带的只数算）
      const detailByRound = new Map<number, number>();
      for (const e of mergedRows) {
        detailByRound.set(e.round, (detailByRound.get(e.round) ?? 0) + (e.missing ?? e.count));
      }
      // 口径（2026-12-10 合并之后）：**两份明细都算**。自己那份额外有 `337` 的自战漏，
      // 联防流水里也可能有自己；逐回合取两份里大的那个，避免同一只被算两次。
      const recByRound = new Map<number, number>(detailByRound);
      if (p.index === self) {
        for (const [r, n] of selfByRound) {
          recByRound.set(r, Math.max(recByRound.get(r) ?? 0, n));
        }
      }
      const leakCount = leakCountOf(recByRound, lostByRound);
      const perRoundLeak = new Map<number, number>();
      for (const r of new Set<number>([...recByRound.keys(), ...lostByRound.keys()])) {
        perRoundLeak.set(r, Math.max(recByRound.get(r) ?? 0, lostByRound.get(r) ?? 0));
      }
      perPlayerRoundLeaks.set(p.index, perRoundLeak);
      // **只拿到数量的回合**（掉血比明细多 / `337` 有计数没明细）：补一行「另有 N 只（未识别）」，
      // 让「漏 N」的摘要和下面每一行加起来对得上。
      const missRows: RecEscapeView[] = [];
      for (const r of new Set<number>([...recByRound.keys(), ...lostByRound.keys()])) {
        const total = Math.max(recByRound.get(r) ?? 0, lostByRound.get(r) ?? 0);
        const detail = detailByRound.get(r) ?? 0;
        if (total > detail) {
          missRows.push({
            round: r,
            enemy: "",
            name: "",
            token: false,
            count: 0,
            missing: total - detail,
          });
        }
      }
      const allRows = [...mergedRows, ...missRows].sort(
        (a, b) => a.round - b.round || (a.enemy || "~").localeCompare(b.enemy || "~"),
      );
      // **悬赏额外怪**：`Records.bounties` 是「这一位在这一回合因悬赏多了哪只」；
      // 对得上的漏怪行标成「悬赏」（用户 2026-12-10），不再写「召唤」。
      const bountyKeys = new Set<string>();
      for (const b of records.bounties ?? []) {
        if (b.owner === p.index) bountyKeys.add(`${b.round}|${b.enemyId}`);
      }
      for (const e of allRows) {
        if (e.enemy && bountyKeys.has(`${e.round}|${e.enemy}`)) e.bounty = true;
      }
      // **一次性道具使用**（ADR-0225）：只有自己那张卡有；老存档没有 `itemUses` → undefined。
      // `Records.itemUses` 是所有装备使用（323），这里只留消耗型（`ChessEntry.consume`）；
      // 目标干员只给 4 个指定道具，其余 / 没解析到都为 null。
      let itemUses: RecItemUseView[] | undefined;
      if (p.index === self && Array.isArray(records.itemUses)) {
        const rows: RecItemUseView[] = [];
        for (const u of records.itemUses as RecItemUse[]) {
          const it = resolver.chessById(u.item, p.index);
          if (!it.item || !it.consume) continue;
          const targetName =
            ITEM_USE_TARGET_NAMES.has(it.name) && u.target
              ? resolver.chessById(u.target, p.index).name
              : null;
          // 驮兽储蓄罐：客户端 shopCoin 使用前后差 1~6 才算数（ADR-0225 实机验证过）；
          // 其他道具不显示金币。老存档 / 没读到 / 对不上 → null（界面写未确认）。
          let coinGain: number | null | undefined;
          if (it.name === COIN_GAIN_ITEM_NAME) {
            const gain =
              typeof u.coinBefore === "number" && typeof u.coinAfter === "number"
                ? u.coinAfter - u.coinBefore
                : null;
            coinGain = gain !== null && gain >= 1 && gain <= 6 ? gain : null;
          }
          rows.push({
            round: u.round,
            item: u.item,
            name: it.name,
            icon: it.charId,
            tier: it.tier,
            targetName,
            coinGain,
          });
        }
        rows.sort((a, b) => a.round - b.round);
        itemUses = rows;
      }
      return {
        index: p.index,
        self: p.index === self,
        title: p.name || `玩家 ${p.index}`,
        band: headerBandId,
        // 查不到名字（数据缺项）也**照实写 id**，不写成「策略未读到」
        bandName: headerHit?.name ?? p.band ?? latest?.bandName ?? latest?.label ?? null,
        bandHp: headerHit?.hp ?? null,
        bandDesc: headerHit?.desc ?? null,
        bandPoints,
        hp: p.hp,
        shopLv: p.shopLv,
        chess: nowChess,
        field: nowSplit.field,
        bench: nowSplit.bench,
        bonds: bondViewsOf(p.bonds, look, layersByRound.get(nowRound), nowChess),
        rounds: roundViews,
        escaped: allRows,
        // 总数 = 合并后的明细只数（`missing` 行也算进 `count`）
        leaks: allRows.reduce((n, e) => n + (e.missing ?? e.count), 0),
        // 界面上的漏怪数（已按掉血补足）；`top` = 有封顶回合，写 `N+`
        leakShown: leakCount.shown,
        leakTop: leakCount.top,
        leakRounds: leakCount.rounds,
        selfLeaks: (p.selfLeaks ?? [])
          .slice()
          .sort((a, b) => a.round - b.round)
          .map((s) => {
            // 明细：老存档没有 `escapes`（只有 count）→ 空数组，界面只画数量
            const escapes = groupEscapes(
              (s.escapes ?? []).map((e) =>
                escapeView({ round: s.round, owner: p.index, enemy: e.enemy, token: e.token }, look),
              ),
            );
            const detailed = escapes.reduce((n, e) => n + e.count, 0);
            return {
              round: s.round,
              count: s.count,
              escapes,
              missing: Math.max(0, s.count - detailed),
            };
          }),
        selfLeakTotal: (p.selfLeaks ?? []).reduce((n, s) => n + Math.max(s.count, (s.escapes ?? []).length), 0),
        itemUses,
        shop: p.index === self ? shopViewOf(records, resolver, p.index) : undefined,
        // 掉线标记（`connectStateType`）：老存档没有 → undefined，卡上不标
        online: typeof p.online === "boolean" ? p.online : undefined,
        offlineAt: typeof p.offlineAt === "number" && p.offlineAt > 0 ? p.offlineAt : undefined,
      };
    });
  rows.sort((a, b) => {
    if (a.self !== b.self) return a.self ? -1 : 1;
    return a.index - b.index;
  });
  // **兜**（ADR-0218）：每回合联防的「实际兜（参与兜）」。
  //   · 实际兜 = 该玩家在联防逐杀表里的击杀数（`killedByPlayer`）；
  //   · 参与兜 = 这一场联防的漏怪池 − 联防中再次漏掉的只数（`369`）；
  //   · 参与兜记给这一回合**所有没漏的玩家**（含没被选进联防的那位），漏了的玩家没有；
  //   · 老存档 / 没发生联防 → 没有 `cover`，界面画 —。
  const helpByRound = new Map<number, RecHelpBattle>();
  for (const hb of records.helpBattles ?? []) helpByRound.set(hb.round, hb);
  const roundLeakTotals = new Map<number, number>();
  for (const m of perPlayerRoundLeaks.values()) {
    for (const [round, n] of m) roundLeakTotals.set(round, (roundLeakTotals.get(round) ?? 0) + n);
  }
  for (const v of rows) {
    const leaks = perPlayerRoundLeaks.get(v.index);
    for (const r of v.rounds) {
      const hb = helpByRound.get(r.round);
      if (!hb) continue;
      // 这一回合漏了的人不参与兜（示例：P1/P2 漏，P3/P4 才有参与兜）。
      if ((leaks?.get(r.round) ?? 0) > 0) continue;
      const pool = hb.pool > 0 ? hb.pool : (roundLeakTotals.get(r.round) ?? 0);
      const part = Math.max(0, pool - (hb.escaped ?? 0));
      const hit = (hb.kills ?? []).find((k) => k.player === v.index);
      r.cover = { actual: hit?.count ?? 0, part };
    }
  }
  return rows;
}

/**
 * 折叠面板的默认开合：**自己展开、别人折叠**。
 *
 * 单独抽出来是因为它要在「换局 / 第一次拿到记录」时重置一次 —— 只按 ref 初始化的话，
 * 记录是异步到的，初始化那一刻还是空的（用户就会看到自己也是折着的）。
 */
export function collapsedOf(view: RecPlayerView): boolean {
  return !view.self;
}

/** 记录块能不能画：一个人都没读到就是 false（画空态，不画一排空卡片） */
export function hasRecords(records: Records | null): boolean {
  return !!records && records.players.some((p) => p.index > 0);
}

/** 一行摘要（浮窗标题那种「3 人 · 12 回合 · 漏 2」） */
/** Unix 秒 → `18:27`（本地时区；0 / 非法值给空串） */
export function clockOf(unixSec: number | null | undefined): string {
  if (!unixSec || !Number.isFinite(unixSec) || unixSec <= 0) return "";
  const d = new Date(unixSec * 1000);
  const p = (n: number) => String(n).padStart(2, "0");
  return `${p(d.getHours())}:${p(d.getMinutes())}`;
}

/**
 * 记录组件标题旁那段时间（用户 2026-11-24：「添加对局开始时间，和对局结束时间（没结束就不显示）」）。
 *
 * - 刚开始、还没结束：`开始 18:27`
 * - 已经结束：`开始 18:27 · 结束 19:02`
 * - 没读到开始时间：空串（不画）
 */
export function sessionTextOf(session: LiveSession | null | undefined): string {
  const start = clockOf(session?.startedAt);
  if (!start) return "";
  const end = clockOf(session?.endedAt);
  return end ? `开始 ${start} · 结束 ${end}` : `开始 ${start}`;
}

/** 悬停：精确到秒 + 阶段 + 结算 JSON 的路径 */
export function sessionTipOf(session: LiveSession | null | undefined): string {
  if (!session || !session.startedAt) return "还没读到这一局的开始时间";
  const p = (n: number) => String(n).padStart(2, "0");
  const full = (sec: number) => {
    const d = new Date(sec * 1000);
    return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}`;
  };
  const lines = [`开始 ${full(session.startedAt)}`];
  if (session.endedAt) lines.push(`结束 ${full(session.endedAt)}`);
  if (session.phase) lines.push(`阶段 ${session.phase}`);
  if (session.saved) lines.push(`结算记录已存：${session.saved}`);
  return lines.join("\n");
}

export function recordsSummaryOf(views: RecPlayerView[]): string {
  if (!views.length) return "";
  const rounds = new Set<number>();
  for (const v of views) for (const r of v.rounds) rounds.add(r.round);
  // 漏怪数用**按掉血补足**后的那份（用户 2026-12-01：封顶 10 血的回合只补得到数量）
  const leaks = views.reduce((n, v) => n + v.leakShown, 0);
  const top = views.some((v) => v.leakTop);
  const parts = [`${views.length} 人`];
  if (rounds.size) parts.push(`${rounds.size} 回合`);
  if (leaks) parts.push(`漏 ${leaks}${top ? "+" : ""}`);
  return parts.join(" · ");
}
