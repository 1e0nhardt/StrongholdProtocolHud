/**
 * 卫戍协议结算称号表（18 个 = 6 个维度 × 3 档）。
 *
 * 来源：`activity_table.json` → `activity.AUTOCHESS.act3autochess.V3_1.playerTitleDataDict`
 * （`V3_1_1` 是同一份）。字段：`type` 维度 / `rank` 0 特殊·1 普通低档·2 普通高档 /
 * `point` 0 特殊·1 普通 / `picId` 客户端图标 / `txt` 中文名。
 *
 * 客户端只在结算名片上显示图标与名字；获得条件由服务端判定，见 `docs/adr/0192-settle-titles.md`。
 */
export interface AutoChessTitle {
  id: string;
  type: string;
  rank: number;
  point: number;
  picId: string;
  txt: string;
  /** 获得条件（官方/PRTS 文案；普通档的数值阈值官方未公开） */
  cond: string;
}

export const AUTOCHESS_TITLES: readonly AutoChessTitle[] = [
  {
    id: "comment_1",
    type: "BOND",
    rank: 0,
    point: 0,
    picId: "comment_icon_1_0",
    txt: "百花齐放",
    cond: "结算时激活 8 个或更多盟约，且盟约之间的最大层数差不超过 20",
  },
  {
    id: "comment_2",
    type: "BOND",
    rank: 1,
    point: 1,
    picId: "comment_icon_1_1",
    txt: "坚实盟约",
    cond: "结算时叠加的盟约总层数达到一定比例（阈值未公开）",
  },
  {
    id: "comment_3",
    type: "BOND",
    rank: 2,
    point: 1,
    picId: "comment_icon_1_2",
    txt: "不朽盟约",
    cond: "结算时叠加的盟约总层数达到更高的比例（阈值未公开）",
  },
  {
    id: "comment_4",
    type: "KILL",
    rank: 0,
    point: 0,
    picId: "comment_icon_2_0",
    txt: "救火队长",
    cond: "结算时参与联防阶段若干轮（官方未公开具体条件）",
  },
  {
    id: "comment_5",
    type: "KILL",
    rank: 1,
    point: 1,
    picId: "comment_icon_2_1",
    txt: "可靠后盾",
    cond: "结算时自己参与联防阶段击败一定数量的敌人（阈值未公开）",
  },
  {
    id: "comment_6",
    type: "KILL",
    rank: 2,
    point: 1,
    picId: "comment_icon_2_2",
    txt: "力挽狂澜",
    cond: "结算时自己参与联防阶段击败更多敌人（阈值未公开）",
  },
  {
    id: "comment_7",
    type: "EQUIP",
    rank: 0,
    point: 0,
    picId: "comment_icon_3_0",
    txt: "精挑细选",
    cond: "结算时装备 3~5 件精锐化装备，且未达成「有备无患 / 万事俱备」",
  },
  {
    id: "comment_8",
    type: "EQUIP",
    rank: 1,
    point: 1,
    picId: "comment_icon_3_1",
    txt: "有备无患",
    cond: "结算时获得若干件装备（阈值未公开）",
  },
  {
    id: "comment_9",
    type: "EQUIP",
    rank: 2,
    point: 1,
    picId: "comment_icon_3_2",
    txt: "万事俱备",
    cond: "结算时获得更多装备（阈值未公开）",
  },
  {
    id: "comment_10",
    type: "COIN",
    rank: 0,
    point: 0,
    picId: "comment_icon_4_0",
    txt: "富贵浮云",
    cond: "结算时造成至少 3 资金损失（未击杀悬赏敌人价值 / 休整期结束时仍有资金被清空）",
  },
  {
    id: "comment_11",
    type: "COIN",
    rank: 1,
    point: 1,
    picId: "comment_icon_4_1",
    txt: "一掷百金",
    cond: "结算时消耗一定资金（阈值未公开）",
  },
  {
    id: "comment_12",
    type: "COIN",
    rank: 2,
    point: 1,
    picId: "comment_icon_4_2",
    txt: "挥金如土",
    cond: "结算时消耗更多资金（阈值未公开）",
  },
  {
    id: "comment_13",
    type: "CHAR",
    rank: 0,
    point: 0,
    picId: "comment_icon_5_0",
    txt: "孤胆先锋",
    cond: "结算阵容至少 3 种精锐化干员，其中 1 名为 Ⅰ 阶，且未达成「汇聚人才 / 精英云集」",
  },
  {
    id: "comment_14",
    type: "CHAR",
    rank: 1,
    point: 1,
    picId: "comment_icon_5_1",
    txt: "汇聚人才",
    cond: "结算时完成一定数量干员的精锐化（阈值未公开）",
  },
  {
    id: "comment_15",
    type: "CHAR",
    rank: 2,
    point: 1,
    picId: "comment_icon_5_2",
    txt: "精英云集",
    cond: "结算时完成更多干员的精锐化（阈值未公开）",
  },
  {
    id: "comment_16",
    type: "DAMAGE",
    rank: 0,
    point: 0,
    picId: "comment_icon_6_0",
    txt: "幕后领袖",
    cond: "结算时队友因你造成的辅助效果获得「中流砥柱 / 绝对核心」",
  },
  {
    id: "comment_17",
    type: "DAMAGE",
    rank: 1,
    point: 1,
    picId: "comment_icon_6_1",
    txt: "中流砥柱",
    cond: "结算时于领袖轮次造成一定比例的伤害（阈值未公开）",
  },
  {
    id: "comment_18",
    type: "DAMAGE",
    rank: 2,
    point: 1,
    picId: "comment_icon_6_2",
    txt: "绝对核心",
    cond: "结算时于领袖轮次造成更高比例的伤害（阈值未公开）",
  },
];

const BY_PIC = new Map(AUTOCHESS_TITLES.map((t) => [t.picId, t]));
const BY_ID = new Map(AUTOCHESS_TITLES.map((t) => [t.id, t]));

/** `comment_icon_1_0` → 表项；对不上就是 `undefined`（不猜）。 */
export function titleByPic(pic: string): AutoChessTitle | undefined {
  return BY_PIC.get(pic);
}

/** `comment_1` → 表项（结算响应里直接给 id 的那条路用）。 */
export function titleById(id: string): AutoChessTitle | undefined {
  return BY_ID.get(id);
}

/** 六个维度的人话名（称号 chip 的分组 / 悬停）。 */
export function titleTypeLabel(type: string): string {
  switch (type) {
    case "BOND": return "盟约";
    case "KILL": return "联防";
    case "EQUIP": return "装备";
    case "COIN": return "资金";
    case "CHAR": return "精锐";
    case "DAMAGE": return "领袖";
    default: return type;
  }
}
