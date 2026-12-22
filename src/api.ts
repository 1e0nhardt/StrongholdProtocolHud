import { invoke } from "./runtime";
import type { CameraProjectionState } from "./cameraProjection";
import type { HudRun } from "./hudModel";
import type { LiveRounds, NetState } from "./liveRounds";
import type { HistoryIndex, MatchFile } from "./matchHistory";
import type { Config, HotkeySpec } from "./types";
import type { LiveAppearance } from "./liveAppearance";

/**
 * 卫戍 HUD 的命令契约（前端 → Rust）。
 *
 * 从根仓的 `src/api.ts` 里精确切出来：**只留 HUD 用得到的那些**，面板的 20 多条
 * （桌宠 / 菜单 / 面板 / 抓帧 / OCR / 观星）一条都不带 —— 独立 app 的 Rust 侧也只剩这些。
 *
 * 名字与根仓保持一致（`open_hud` 除外：新 app 里记录板就是主窗口，启动即显示），
 * 这样阶段 3 搬 Rust 时命令表可以原样对照，不用两边改名。
 */
/**
 * 数据包与**当前这一局**的赛季对不对得上（ADR-0187）。
 *
 * 判据只看对局帧里的 `stageId` 前缀（`act3autochess_m03` → `act3autochess`）：`300` 是无条件
 * 读字符串的，天然跨赛季。**版本闸（ADR-0183）拦不住只换活动数据的补丁**——那种补丁的
 * `GameAssembly.dll` / `global-metadata.dat` 长度不变，但盟约那 26 条的 `identifier → bondId`
 * 已经重排，于是层数 / 悬赏 / 策略会挂到别的名字上。
 *
 * `mismatch` 时前端把跨赛季会重排的四张表（盟约 / 策略 / 机变 / 悬赏）降级成 id，不查名字。
 */
export interface SeasonCheck {
  /** `ok` 与数据包同季 / `mismatch` 明确不同季 / `unknown` 还没看到本赛季的对局（不判） */
  state: "ok" | "mismatch" | "unknown";
  /** 契约里那一季（数据包）的 id，如 `act3autochess` */
  expectedAct: string;
  /** 契约里的数据版本（上屏用） */
  dataVersion: string;
  /** 本会话对局帧里看到的赛季 id（通常只有一个） */
  observedActs: string[];
  /** 一句话结论（自检面板悬停与 app.log 共用） */
  detail: string;
}

/** 自检结果（Rust `self_check`）：回答「为什么没数据」 */
export interface SelfCheck {
  appVersion: string;
  /**
   * 构建指纹（ADR-0202）：这个 exe 是哪个 commit、哪天编的。
   *
   * CI 编的填 tag 对应的 commit（7 位），本地编的填本机 sha 或 `local`（干净检出、没有 .git）。
   * 用户拿它对着发布页 / `git rev-list -n1 <tag>` 自己核，不依赖任何外部服务。
   */
  build?: { commit: string; time: string };
  /**
   * 本机客户端与编译期契约的比对（ADR-0183）。
   *
   * `mismatch` 时内存读取会被拦下（实况窗状态标「版本不符」，`LiveRounds.phase === "build"`）：
   * 偏移是按契约那一版 pin 的，读错了画上屏比读不到更糟。抓包那条线不受影响。
   */
  gameBuild: {
    state: "ok" | "mismatch" | "no-game" | "unknown";
    /** 契约那一版客户端（如 `2.8.01`） */
    expectedVersion: string;
    expectedMetadataBytes: number;
    expectedAssemblyBytes: number;
    /** 本机读到的两个文件大小（null = 没读到） */
    actualMetadataBytes: number | null;
    actualAssemblyBytes: number | null;
    /** 一句话结论（自检面板悬停与 app.log 共用） */
    detail: string;
  };
  /** 数据包与当前对局的赛季比对（ADR-0187）：不同季时四张会重排的表只写 id */
  season: SeasonCheck;
  /** WebView2 运行时版本（ADR-0186）：渲染类问题先看这一格；null = 没读到 */
  webview2: string | null;
  net: { lastError?: string; frames?: number; syncs?: number };
  netRunning: boolean;
  /** 抓包在跑、上行也攒了，却一个下行都收不到 —— 多半是防火墙没放行（ADR-0171） */
  netInboundBlocked: boolean;
  visible: boolean;
  /** 全局热键 Ctrl+Alt+H（显示/隐藏）注册上了吗；false = 被别的程序占着 */
  hotkeyToggle: boolean;
  /** 前台是不是铺满显示器的窗口（独占全屏会盖住 HUD，属已知边界） */
  foregroundFullscreen: boolean;
  /** 信息窗此刻可见吗（ADR-0099） */
  infoVisible: boolean;
  /** 实况窗的「用户意图」——应用栏 `hud` 开关画的是它 */
  liveWanted: boolean;
  /** 游戏进程还开着吗（关掉游戏之后看板不该留在桌面上） */
  gameRunning: boolean;
  /** 前台是游戏本体吗 */
  gameForeground: boolean;
  /** 前台是本 app 自己的窗口吗（点信息窗不算离开游戏） */
  selfForeground: boolean;
  /** 这个「本 HUD 在前台」是不是从游戏点过来的（游戏本来在后台时点信息窗不算） */
  selfFromGame: boolean;
  /** 托盘图标建起来了吗（false = 「最小化到托盘」会把窗口找不回来） */
  trayOk: boolean;
}

/** OBS 浏览器源状态（Rust `obs_status` / `obs_set`，ADR-0226） */
export interface ObsStatus {
  enabled: boolean;
  port: number;
  running: boolean;
  error: string | null;
  /** 给 OBS 浏览器源填的地址（只显示，不自动打开） */
  url: string;
}

/** 两个窗口的状态（Rust `hud::hud_state_of`，ADR-0099） */
export interface HudState {
  /** 实况窗此刻真的可见（= 意图 && 游戏开着 && 前台是游戏或本 HUD） */
  visible: boolean;
  /** 信息窗可见吗 */
  infoVisible: boolean;
  /** 实况窗的「用户意图」（应用栏 `hud` 开关 / 托盘勾选） */
  liveWanted: boolean;
  /** 游戏进程还开着吗 */
  gameRunning: boolean;
  /** 前台是游戏本体吗 */
  gameForeground: boolean;
  /** 前台是本 app 自己的窗口吗 */
  selfForeground: boolean;
  /** 本 HUD 这个前台是不是从游戏点过来的（只有它为真，实况窗才留住） */
  selfFromGame: boolean;
  /** `Ctrl+Alt+H`（信息窗 显示 / 隐藏）注册上了吗 */
  hotkeyToggle: boolean;
  /** 托盘图标建起来了吗 */
  trayOk: boolean;
}

/** 一条服务端盟约（`AutoChessBattleChessBondInfo`）：`stack` 才是层数（ADR-0047 §3.3） */
export interface PrepBondEntry {
  /** `bondIdentifier`，与 `autochess_bonds.json` 的 `identifier` 同一套 */
  id: number;
  /** **持久层数**（`stackCnt`；整局只增不减） */
  stack: number;
  /** 本场临时层（`stackTmpCnt`；备战期 0） */
  tmp: number;
  /** 在场人数（`charCnt`） */
  chars: number;
  /** 服务端 `isActive` */
  active: boolean;
}

/** 一位玩家某一回合的捕获（首拍 / 末拍） */
export interface PrepBondRow {
  round: number;
  uid: number;
  /** 命中的槽位偏移（`AutoChessBattlePreparationStatus` 上认出来的那个） */
  slot: number;
  first: PrepBondEntry[];
  last: PrepBondEntry[];
}

/** 探针出口：扫过多少拍 / 命中几次 / 最近一拍的状态 + 每个 (回合, 玩家) 的首末拍 */
export interface PrepBondProbe {
  ticks: number;
  hits: number;
  /** `entries=4 state=3 round=7` 这种；没数据时看它就知道卡在哪一层 */
  why: string;
  rows: PrepBondRow[];
}

/** 覆盖层上的一条线（`points` 是**底图像素**：910×512 坐标系，ADR-0071） */
export interface RouteOverlayStroke {
  color: string;
  dashed: boolean;
  points: [number, number][];
}

/** 原地不动的路线（首领）画的那枚点 */
export interface RouteOverlayMarker {
  color: string;
  x: number;
  y: number;
}

/**
 * 游戏画面路线覆盖层的载荷（HUD 窗 → Rust → `hud-overlay` 窗）。
 *
 * 坐标只到「底图像素」为止：再往外那一步是**单应矩阵**（底图像素 → 归一化客户区，行主序 9 个数），
 * 覆盖层拿它乘自己的视口尺寸 —— 于是 DPI / 分辨率换了也不用重算。
 */
export interface RouteOverlayPayload {
  /** 这张底图的键（`<地形>-<场地号>`，如 `m09-1`），只用来对账 */
  stageKey: string;
  imageWidth: number;
  imageHeight: number;
  homography: number[];
  strokes: RouteOverlayStroke[];
  markers: RouteOverlayMarker[];
}

/** 覆盖层当前状态（窗口盖住哪块屏幕也是它报的） */
export interface RouteOverlayState {
  visible: boolean;
  payload: RouteOverlayPayload | null;
  /** 覆盖层窗口的物理像素矩形（找不到游戏窗口时退回主显示器） */
  rect: { x: number; y: number; width: number; height: number } | null;
}

export const api = {
  getConfig: () => invoke<Config>("get_config"),
  saveConfig: (config: Config) => invoke<void>("save_config", { config }),
  /** 把启动 / 渲染里程碑写进 app.log（带标签，诊断用；写不进去也无所谓） */
  logMark: (msg: string) => invoke<void>("log_mark", { msg }).catch(() => {}),
  /**
   * 相机机位档位（`AutoChessCameraPlugin.m_positionType`，ADR-0081 / ADR-0082）。
   *
   * 准备阶段靠它分辨「商店开 / 关」：覆盖层按相位挑机位单应（ADR-0079）。`null` = 还没定位到相机。
   * 做成命令而不是快照字段，是因为快照只有内存扫描在跑时才更新 —— 单人局没有 `300`、扫描不开。
   */
  cameraPositionType: () => invoke<number | null>("camera_position_type").catch(() => null),
  /**
   * 相机位置（世界坐标 `[x, y, z]`，ADR-0086）。`null` = 还没定位到相机。
   *
   * 位姿比档位通用：档位是「这张地图自己的选项下标」，位姿在世界坐标里、同一张图同一相位固定，
   * 所以前端可以「教一次、记住」——按最近位姿自动认相位。
   */
  cameraPose: () => invoke<number[] | null>("camera_pose").catch(() => null),
  /**
   * 上面两个读数有多旧（毫秒，ADR-0125）。`null` = 还没读到过。
   *
   * 探针丢地址时会全量扫堆（实测 16.5 s），这期间档位 / 位姿都停在上一拍；不带年龄的读数
   * 分不清「没变」和「没读」。
   */
  cameraAge: () => invoke<number | null>("camera_age").catch(() => null),
  /**
   * 解析投影的输入（ADR-0198 影子模式）：位姿 + 当前档 + 该档机位 + 游戏客户区尺寸。
   *
   * 覆盖层仍按旧标定画线；这一份只用来算第二套线、写 `[route-shadow]` 日志。
   */
  cameraProjectionState: () =>
    invoke<CameraProjectionState | null>("camera_projection_state").catch(() => null),

  // ---- 两个记录板家族窗口 ----
  /** 收起 HUD（新 app 里 = 退出进程，见 `close_hud`） */
  closeHud: () => invoke<void>("close_hud"),
  /** 实况窗是内容尺寸：宽固定 336，高度由前端量出 `.hud` 后交给窗口（Rust 只夹取） */
  resizeHud: (height: number) => invoke<void>("resize_hud", { height }),
  /** 窗口状态（两窗可见性 / 实况窗意图 / 游戏前台 / 热键 / 托盘，ADR-0099） */
  hudState: () => invoke<HudState>("hud_state"),
  /**
   * 「hud」那枚开关：设实况窗的**用户意图**。
   *
   * 实况窗的实际可见 = 意图 && 游戏在前台 —— 自动隐藏不会覆盖这里设的值（ADR-0099）：
   * 意图为开、游戏不在前台时窗口仍然藏着，等游戏回到前台自己出来。
   */
  setLive: (visible: boolean) => invoke<HudState>("hud_set_live", { visible }),
  /** 「最小化到托盘」：藏信息窗；回来走托盘左键或 `Ctrl+Alt+H` */
  hideInfo: () => invoke<HudState>("hud_hide_info"),
  /**
   * 拖动窗口（`pointerdown` 时调一次，`pointerup` 时 `dragEnd`）。
   *
   * 不走 `data-tauri-drag-region`：那套原生移动要窗口拿到激活，而游戏全屏时前台被它钉住 ——
   * 点我们的窗口会激活失败，原生拖动中途被打断（ADR-0100）。
   */
  dragWindow: (label: "hud" | "hud-info") => invoke<void>("hud_drag", { label }),
  /** 拖动结束（`pointerup` / `pointercancel` / 丢指针捕获） */
  dragEnd: () => invoke<void>("hud_drag_end"),

  // ---- 记录板数据（补丁命令，只写一个字段）----
  /** 权威快照：Rust 内存里的 `config.hudRun`（建窗与挂载之间可能错过一次广播） */
  hudRunSnapshot: () => invoke<HudRun | null>("hud_run_snapshot"),
  /** 本局记录板落盘：只写 `config.hudRun` 这一个字段 */
  saveHudRun: (run: HudRun | null) => invoke<void>("save_hud_run", { run }),
  /** 实机战场图的手动标定落盘（同样是补丁命令） */
  saveStageCalibrations: (calibrations: Record<string, number[]> | null) =>
    invoke<void>("save_stage_calibrations", { calibrations }),
  /** 棋子图鉴：每个干员的额外加成档位（补丁命令，只写 `config.chessBonus`） */
  saveChessBonus: (bonus: Record<string, number>) => invoke<void>("save_chess_bonus", { bonus }),
  /** 棋子图鉴：按玩家 box 的真实养成读默认档位（`charId → 0..3`；只读游戏内存） */
  playerChessTiers: () => invoke<Record<string, number>>("player_chess_tiers"),
  /**
   * 实况窗卡片布局（ADR-0143）：`{ width, cards }` 一次写两个字段 ——
   * `config.liveWidth`（240~480，缺省 320）与 `config.liveCards`（每张卡片的显示 / 默认折叠）。
   *
   * Rust 侧落盘后广播 `live-layout` 并**重摆实况窗**（宽度是窗口尺寸，不是 CSS），
   * 前端两个窗口都靠广播同步，所以这里不需要返回值。
   */
  saveLiveLayout: (layout: { width: number | null; cards: Record<string, { on?: boolean; folded?: boolean }> | null }) =>
    invoke<void>("save_live_layout", { layout }),
  /**
   * 实况窗外观（ADR-0236）：四级字号 / 文字透明度 + 卡片底色 / 不透明度 / 显示方式 / 密度。
   * Rust 落盘后广播 `live-appearance`，两个窗口各自的 config 副本一起更新。
   */
  saveLiveAppearance: (appearance: LiveAppearance) =>
    invoke<void>("save_live_appearance", { appearance }),
  /** 两条热键此刻各自登记上了没有（`false` = 被别的程序占着；ADR-0144） */
  hotkeyState: () => invoke<{ toggle: boolean; shot: boolean }>("hotkey_state"),
  /** OBS 浏览器源（ADR-0226）：当前状态 / 改开关与端口（立即启停，落盘） */
  obsStatus: () => invoke<ObsStatus>("obs_status"),
  setObs: (enabled: boolean, port: number) => invoke<ObsStatus>("obs_set", { enabled, port }),
  /**
   * 改全局热键（ADR-0144）：落盘 + 叫醒热键线程重新登记。
   *
   * 登记结果不从这里返回 —— 线程登记完会广播 `hotkey-state`（`WM_HOTKEY` 只能投给
   * 注册它的那个线程，所以登记必须发生在那边）。
   */
  setHotkeys: (hotkeys: { toggle: HotkeySpec; shot: HotkeySpec }) =>
    invoke<void>("hud_set_hotkeys", { hotkeys }),

  // ---- 游戏画面路线覆盖层（ADR-0071）----
  /** 把路线铺到游戏画面上（窗口按游戏客户区定位、点击穿透）；返回它盖住的那块矩形 */
  showRouteOverlay: (payload: RouteOverlayPayload) =>
    invoke<RouteOverlayState>("show_route_overlay", { payload }),
  /** 收起覆盖层（不销毁窗口，下次 `show` 只是再摆一次） */
  hideRouteOverlay: () => invoke<RouteOverlayState>("hide_route_overlay"),
  /** 覆盖层当前状态 / 最近一次的载荷（窗口自己挂载时补一次快照） */
  routeOverlayState: () => invoke<RouteOverlayState>("route_overlay_state"),
  /**
   * **截图**（ADR-0124）：抓一张游戏客户区，PNG 与同名 JSON 落到 `<appdata>/shots/`。
   *
   * `meta` 是「当时是什么状态」（场地 / 相位 / 相机位姿 / 回合…）—— 机位常量离线反解就靠它。
   * 返回 PNG 的绝对路径。
   */
  overlayShot: (meta: unknown) => invoke<string>("overlay_shot", { meta }),

  // ---- 两条输入线（正常运行由 Rust 自动编排，这两条只留给排查）----
  roundsStart: (force = false) => invoke<LiveRounds>("rounds_start", { force }),
  roundsStop: () => invoke<LiveRounds>("rounds_stop"),
  roundsState: () => invoke<LiveRounds>("rounds_state"),
  netStart: () => invoke<NetState>("net_start"),
  netStop: () => invoke<NetState>("net_stop"),
  netState: () => invoke<NetState>("net_state"),

  // ---- debug：本回合敌人四维实测（只在 DEV 构建里调）----
  enemyStatsStart: () => invoke<LiveRounds>("enemy_stats_start"),
  enemyStatsStop: () => invoke<LiveRounds>("enemy_stats_stop"),

  /** 盟约层数探针（ADR-0047 §3.3）：服务端那份每人 `bonds` 的 `stackCnt` 才是层数 */
  prepBondsProbe: () => invoke<PrepBondProbe>("prep_bonds_probe"),

  // ---- 对局历史（ADR-0065）：读 matches/ 下已经落盘的每一局 ----
  /** 扫 `matches\`：每份一条摘要（按开始时间倒序） */
  historyList: () => invoke<HistoryIndex>("history_list"),
  /** 读整份（前端再用 `playerViewsOf` 摊成卡片） */
  historyGet: (file: string) => invoke<MatchFile>("history_get", { file }),
  /** 删一份（同时摘掉 `saved-seeds.tsv` 的那一行；前端两步确认） */
  historyDelete: (file: string) => invoke<void>("history_delete", { file }),
  /** 在资源管理器里定位；`file` 为空 = 打开 `matches\` */
  historyReveal: (file?: string | null) => invoke<void>("history_reveal", { file: file ?? null }),

  // ---- 自检（阶段 4：独立 app 之后用户要能自己看出「为什么没数据」）----
  //
  // 提权不在这里（ADR-0182）：清单是 requireAdministrator，双击就弹 UAC，拿不到就直接退出，
  // 所以没有「未提权」这个状态可查、也没有「以管理员重启」这条命令。
  selfCheck: () => invoke<SelfCheck>("self_check"),
  /** 打开数据目录（`%APPDATA%\com.arknights.strongholdhud`），返回那个路径（ADR-0184） */
  openDataDir: () => invoke<string>("open_data_dir"),
  /**
   * 导出诊断包（ADR-0184）：日志（含滚过的几份）+ `summary.json`，落
   * `diagnostics\diag-<stamp>\`，导完在资源管理器里打开，返回目录路径。
   *
   * `stamp` 用本地时间 `YYYY-MM-DD-HH-MM-SS`（本仓没有日期库，历法不在 Rust 里算）；
   * 其余字段只放小对象（数据包 manifest 版本这类），别塞实时快照。
   */
  exportDiagnostics: (meta: { stamp?: string; [k: string]: unknown }) =>
    invoke<string>("export_diagnostics", { meta }),
};
