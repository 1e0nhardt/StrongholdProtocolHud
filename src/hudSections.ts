/**
 * HUD 的「块」台账与它们归哪个窗口（纯内核：不碰 DOM / Tauri / 配置读写）。
 *
 * 口径（`docs/adr/0091`）：七个组件浮窗与「停靠 / 浮动」布局整套下线，HUD 只剩两个记录板家族窗口：
 *
 * | 窗口 label | 角色 | 装什么 |
 * |---|---|---|
 * | `hud` | 实况窗（固定 336 宽、高度跟内容、**默认点击穿透**） | `status` / `bonds` / `bounty` |
 * | `hud-info` | 信息窗（普通置顶窗、用户自由缩放、不穿透） | `enemies` / `chess` / `records` / `debug` |
 *
 * 这份台账是**唯一一份**：`HudApp.vue` 按它决定每个窗口画哪几块，`verify_hud.mjs` 按它验分组。
 * 每块都常显 —— 没有「浮动」这回事（ADR-0091 §3）；实况窗那六张**卡片**的显示 / 默认折叠
 * 是另一套偏好，见本文件下面的 `LIVE_CARDS`（ADR-0143）。
 */

/** 组件的 id（`HudApp.vue` 的 `showsHere` 与自检文案里的键） */
export type HudComponentId =
  | "status"
  | "bonds"
  | "output"
  | "enemies"
  | "chess"
  | "bounty"
  | "records"
  | "debug";

/** 记录板家族的两个窗口（`hud-overlay` 不在这套里：它只画线，挂 `StageOverlay.vue`） */
export type HudWindowGroup = "live" | "info";

export interface HudSectionSpec {
  id: HudComponentId;
  /** 块标题（`section-title` 与自检 / 文档里用的名字） */
  title: string;
  /** 一句话说明这一块是什么（悬停用） */
  hint: string;
  /** 归哪个窗口 */
  group: HudWindowGroup;
}

/** 实况窗的 label（`tauri.conf.json` / `main.ts` / `hud.rs::HUD_LABEL` 同名） */
export const HUD_LIVE_LABEL = "hud";

/** 信息窗的 label（同上，`hud.rs::INFO_LABEL`） */
export const HUD_INFO_LABEL = "hud-info";

/** 按窗口里的**渲染顺序**排：实况窗三块在上，信息窗四块在下 */
export const HUD_SECTIONS: readonly HudSectionSpec[] = [
  {
    id: "status",
    title: "游戏状态",
    hint: "难度 / 回合 / 阶段 / 倒计时 + 回合计数 + 本回合出怪",
    group: "live",
  },
  {
    id: "bonds",
    title: "盟约",
    hint: "本局可用的主要 / 附加盟约",
    group: "live",
  },
  {
    id: "bounty",
    title: "悬赏",
    hint: "本回合悬赏额外怪 + 6 张候选卡",
    group: "live",
  },
  {
    id: "output",
    title: "输出",
    hint: "本回合我方每名干员的总输出（含小怪）+ 合计",
    group: "live",
  },
  {
    id: "enemies",
    title: "敌人图鉴",
    hint: "7 类特训敌人与首领",
    group: "info",
  },
  {
    id: "chess",
    title: "棋子图鉴",
    hint: "本季干员棋子：等阶 / 态 / 盟约 / 卫戍特质",
    group: "info",
  },
  {
    id: "records",
    title: "对局记录",
    hint: "每位玩家一块卡片：策略 / 布阵 / 盟约 / 漏怪",
    group: "info",
  },
  {
    id: "debug",
    title: "内存转储（临时）",
    hint: "每拍读到的内存原文（排查用）",
    group: "info",
  },
];

/**
 * 窗口 label → 分组。**只认 `hud` 是实况窗**：其余（`hud-info`、以及浏览器预览里
 * 认不出的 label）都按信息窗画 —— 信息窗是不穿透的那一面，认错时至少还能操作。
 */
export function groupOfLabel(label: string): HudWindowGroup {
  return label === HUD_LIVE_LABEL ? "live" : "info";
}

/** 这一组里的块（按渲染顺序） */
export function sectionsOf(group: HudWindowGroup): HudSectionSpec[] {
  return HUD_SECTIONS.filter((s) => s.group === group);
}

/** 这一块画在这个分组里吗 */
export function showsIn(group: HudWindowGroup, id: HudComponentId): boolean {
  return HUD_SECTIONS.some((s) => s.id === id && s.group === group);
}

/** 块的中文名（`section-title` / 文案用；查不到就退回 id） */
export function titleOf(id: HudComponentId): string {
  return HUD_SECTIONS.find((s) => s.id === id)?.title ?? id;
}

/**
 * **实况窗的卡片台账**（ADR-0143）。
 *
 * 上面那份 `HUD_SECTIONS` 是「块归哪个窗口」；这一份是实况窗里**一张一张卡**的清单 ——
 * 设置页按它画「显示 / 默认折叠」两列，`HudApp.vue` 按它决定画不画、默认折不折。
 * 两张表不能合并：`status` 一个 section 里装着「出现回合」和「本回合出怪」两张卡，
 * 而输出卡（`output`）只在有数据时出现、本身就是自己的 section。
 *
 * 顺序 = 实况窗里的渲染顺序。
 */
export type LiveCardId = "boss" | "bonds" | "rounds" | "mobs" | "output" | "bounty";

export interface LiveCardSpec {
  id: LiveCardId;
  /** 设置页里那一行的名字（与卡片块头一致） */
  title: string;
}

export const LIVE_CARDS: readonly LiveCardSpec[] = [
  { id: "boss", title: "本局首领" },
  { id: "bonds", title: "盟约" },
  { id: "rounds", title: "出现回合" },
  { id: "mobs", title: "本回合出怪" },
  { id: "output", title: "输出" },
  { id: "bounty", title: "悬赏" },
];

/** 实况窗卡片宽度（CSS 像素）：默认 320，设置里 260~480（Rust `hud::live_width` 同一口径） */
export const LIVE_WIDTH_DEFAULT = 320;
export const LIVE_WIDTH_MIN = 260;
export const LIVE_WIDTH_MAX = 480;

