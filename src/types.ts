import type { HudRun } from "./hudModel";
import type { LiveAppearance } from "./liveAppearance";

/**
 * 卫戍 HUD 自己的配置形状（独立 app 之后它只关心这一局与自己的窗口）。
 *
 * 与面板的 `Config` 分开是刻意的：HUD 不存干员 box / 集成战略期数 / 桌宠位置。
 * 窗口的位置与尺寸（`hudPos` / `hudInfoPos` / `hudInfoSize`）由 Rust 侧在拖动 / 缩放后
 * 防抖落盘，前端只读、不写（`save_config` 的 keep 会保住它们）。
 */
export type { RichTextData } from "@kit/dataTypes";

export interface HudPos {
  x: number;
  y: number;
}

/** 信息窗的尺寸（逻辑像素，由 Rust 侧读写） */
export interface HudSize {
  width: number;
  height: number;
}

/** 一张实况窗卡片的偏好（ADR-0143）：缺省 = 显示 + 展开 */
export interface LiveCardPref {
  /** 这张卡片画不画（缺省 true） */
  on?: boolean;
  /** 默认折叠（缺省 false = 默认展开） */
  folded?: boolean;
}

/**
 * 一条全局热键（ADR-0144）：`text` 只用于显示，Rust 只认 `vk` + 四个修饰键
 * （`RegisterHotKey` 的 virtual-key / fsModifiers）。
 */
export interface HotkeySpec {
  /** 显示名：`Ctrl+Alt+H` */
  text: string;
  /** Windows 虚拟键码（1..255；字母 `A` = 65，`F1` = 112） */
  vk: number;
  ctrl: boolean;
  alt: boolean;
  shift: boolean;
  win: boolean;
}

export interface Config {
  alwaysOnTop: boolean;
  /** 本局记录板（`HudRun` 的形状由 `hudModel.ts` 拥有） */
  hudRun?: HudRun | null;
  /** 实况窗（`hud`）位置（拖动结束后由 Rust 防抖落盘） */
  hudPos: HudPos | null;
  /** 信息窗（`hud-info`）位置（同上） */
  hudInfoPos: HudPos | null;
  /** 信息窗（`hud-info`）尺寸：用户拖多大就是多大（ADR-0091 §5） */
  hudInfoSize: HudSize | null;
  /**
   * 实况窗卡片宽度（CSS 像素，ADR-0143）：缺省 / `null` = 320。
   * 写入口是补丁命令 `save_live_layout`（落盘 + 广播 + 重摆实况窗），前端不直接改窗口尺寸。
   */
  liveWidth?: number | null;
  /**
   * 实况窗每张卡片的偏好（ADR-0143）：键 = `LiveCardId`，缺省 = 显示 + 展开。
   * 回看口径：`liveCards[id].on === false` = 不画；`folded === true` = 默认折叠。
   */
  liveCards?: Record<string, LiveCardPref> | null;
  /**
   * 实况窗外观（ADR-0236 / 0237）：四级字号 / 文字透明度 / 文字颜色 + 卡片底色 /
   * 不透明度 / 显示方式 / 密度。缺省 / null = 全部用默认（即现状）；写入口是补丁命令
   * `save_live_appearance`。
   */
  liveAppearance?: LiveAppearance | null;
  /**
   * 全局热键（ADR-0144）：`toggle` = 显示 / 隐藏信息窗，`shot` = 截图。
   * 缺省 `Ctrl+Alt+H` / `Ctrl+Alt+S`；写入口是 `hud_set_hotkeys`（落盘 + 重登记 + 广播）。
   */
  hotkeys?: { toggle?: HotkeySpec | null; shot?: HotkeySpec | null } | null;
  /** 实机战场图的手动标定：键 `<地形id>-<场地号>`，值 = 4 个角点像素坐标（覆盖数据包里的同名键） */
  act3StageCalibrations?: Record<string, number[]> | null;
  /**
   * 棋子图鉴：每个干员的额外加成档位（`{ "<charId>": 0..3 }`）。
   * 缺省 = 3（精二60级）；写入口是补丁命令 `save_chess_bonus`（ADR-0089）。
   */
  chessBonus?: Record<string, number> | null;
  /**
   * 记录页「我方输出」用哪一档（ADR-0204 §17）：
   * `false` / 缺省 = **对领袖**（上行 `341` 逐击，默认）；`true` = 客户端统计的总输出（含小怪）。
   */
  recordOutputTotal?: boolean;
  /**
   * 信息窗退出按钮的默认行为（ADR-0235）：
   * `true` / 缺省 / 缺失 = **二次确认**（点 ✕ 先弹确认卡）；只有显式 `false` = 直接退出。
   */
  infoExitConfirm?: boolean;
  /**
   * OBS 浏览器源（ADR-0226）：默认关闭；端口缺省 17310。
   * 写入口是补丁命令 `obs_set`（Rust 落盘 + 立即启停），整份 `save_config` 不会改它。
   */
  obsEnabled?: boolean;
  obsPort?: number;
}

/** OBS 浏览器源（ADR-0226）的端口口径：Rust `config::obs_port_ok` 与设置页共用。 */
export const OBS_PORT_DEFAULT = 17310;
export const OBS_PORT_MIN = 1024;
export const OBS_PORT_MAX = 65535;

/**
 * **首领在卫戍协议里的实际数据**（敌人详情页「卫戍数据」区，ADR-0121）。
 *
 * 静态那几项来自活动表 `autochess_enemies.json`（`bossInfoDict` / `bossEnemyMap`），
 * `measuredHp` 是本局 HUD 从内存读到的领袖总生命（只有首领回合才有）。
 */
export interface GarrisonInfo {
  /** oss_4 这种 */
  bossId: string;
  /** 是不是隐藏首领（isHidingBoss；隐藏首领在 R15 隐秘核心出现） */
  isHiding: boolean;
  /** 本局模式（mode_multi_abyss 这种），用来高亮对应难度那一格 */
  modeId: string;
  /**
   * **各难度模式的表值**（loodDataDict）：标准 / 险境 / 绝境 / 终极，只要生命。
   * 值 = null 表示表里没有这一档。
   */
  tiers: { tier: string; modeId: string; hp: number | null }[];
}
