import { solveHomography, type Pt } from "@kit/homography";

/**
 * 相机解析投影（ADR-0172 唯一路径 / ADR-0194 两套场地根）：「格(col,row) → 屏幕物理像素」的纯函数。
 *
 * 公式与常量来自 `docs/research/相机解析投影.md` §2 / §4.1：
 *
 *   O      = (pos − m_option[posType]) + K
 *   P      = O + col·A + row·B
 *   rel    = R · (P − pos)                 # R = qmat(quat)ᵀ（世界 → 相机）
 *   x_px   = CX + F · rel.x / rel.z
 *   y_px   = CY − F · rel.y / rel.z
 *
 * 覆盖层（`hud-overlay`）唯一的几何来源：`HudApp.vue` 拿 `modelHomographyDetailed()` 把格坐标
 * 铺到游戏客户区上。同一张场地的棋子在**两组镜头格**下摆在两个世界位置（见 `CAMERA_ARENA_SHIFT`），
 * 所以这里要试两套场地根。
 */

/** 相机这一拍的输入（来自 `camera_projection_state` 命令）。 */
export interface CameraProjectionState {
  pos: [number, number, number];
  quat: [number, number, number, number];
  fov: number;
  posType: number;
  /** `m_option[posType]` = `(x, y, z, size)`；读不到就是 `null`。 */
  option: [number, number, number, number] | null;
  /** 整张每档机位表（ADR-0194）：`[posType, [x, y, z, size]]`，算场地根候选要用。 */
  options: [number, number[]][] | null;
  /** 游戏客户区物理像素 `[w, h]`；找不到游戏窗口就是 `null`。 */
  client: [number, number] | null;
}

/** `projectGrid` 实际需要的字段（测试 / 离线复算时可以手搓）。 */
export interface CameraView {
  pos: [number, number, number];
  quat: [number, number, number, number];
  option: [number, number, number, number];
  client: [number, number];
  /**
   * 同一视角家族（`posType` 1..4 / 5..8 / 23..26 …）的四个镜头格锚点 `(x, y, z)`。
   * 缺省 = 只试原场地根与兜底常量（ADR-0194）。
   */
  anchors?: ReadonlyArray<readonly [number, number, number]>;
}

/** 格的两个基向量（世界坐标，单位：世界长度/格）。 */
export const CAMERA_A: number[] = [0.861514, 0.012218, 0.026898];
export const CAMERA_B: number[] = [0.015884, -0.941092, -0.055452];
/** 内参（像素，基准 2560×1440）。 */
export const CAMERA_F = 2205.836;
export const CAMERA_CX = 1322.281;
export const CAMERA_CY = 818.575;
/** `O = (pos − m_option[posType]) + K` 的常量（m10 / m06 算出来逐位一致；ADR-0194 补了第二套根）。 */
export const CAMERA_K: number[] = [-24.858, -6.759, 7.104];
/** 常量是在这个分辨率下拟合的；别的客户区按比例缩放。 */
export const CAMERA_BASE_W = 2560;
export const CAMERA_BASE_H = 1440;

/**
 * 四元数 `(x, y, z, w)` → **世界 → 相机** 的旋转矩阵（行主序 9 个数）。
 *
 * 游戏里 `m_cacheCameraRotation` 是「局部 → 世界」，所以这里构造完再转置。
 */
export function worldToCamera(q: number[]): number[] {
  const [x, y, z, w] = q;
  const m = [
    1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w),
    2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w),
    2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y),
  ];
  return [m[0], m[3], m[6], m[1], m[4], m[7], m[2], m[5], m[8]];
}

/**
 * 兜底的第二套「场地根」平移（世界坐标，ADR-0194）。
 *
 * 实机发现（2026-12-12 R7，m10 联机局）：同一张战场，相机档位落在另一组镜头格上时
 * （`posType` 3/4、7/8、25/26 这一组，`m_option` 的 x 是 `+13` 而不是 `-22`），
 * `pos − m_option[posType]` **一模一样**，但棋盘实际摆在另一个位置 —— 用 `K` 算出来的四角
 * 全落在相机背后（`rel.z ≤ 0`），覆盖层于是什么都不画。
 *
 * 这个向量（x +35 / y +29 / z 0）就是 ADR-0126 记的「场地间世界平移」，也是同一视角家族里
 * 两组镜头格之间**对角线**的那一格。但它只是四种组合里的一种 —— 2026-12-13 00:06 又撞上
 * `posType=6`（同一家族里「换 y 不换 x」那一格，需要 `(0, 29)`），所以真正落地的是
 * `arenaCandidates()`：**从 `m_option` 表里现算同组四个锚点的位移**，这个常量只当兜底。
 */
export const CAMERA_ARENA_SHIFT: number[] = [35, 29, 0];

/** 一个候选场地根：在原场地根上再加 `(dx, dy)` 世界平移 */
export interface ArenaCandidate {
  dx: number;
  dy: number;
  /** 这个候选是怎么来的（只进日志）：`base` 原根 / `anchor` 同组锚点 / `legacy` 兜底常量 */
  from: "base" | "anchor" | "legacy";
}

/**
 * 这一拍该试哪几个场地根（ADR-0194 修订）。
 *
 * 来源是 `m_option` 表里**同一视角家族**（`posType` 1..4 手牌 / 5..8 商店 / 23..26 作战 …）
 * 的四个锚点：每个锚点代表棋盘可能被摆的一个世界位置，位移取「锚点 − 组内最小锚点」，
 * 组内最小锚点就是原来 `K` 拟合时用的那个位置（位移 `(0,0)`）。
 *
 * **只认「2×2 矩形」的家族**：四个锚点必须恰好两个 x、两个 y（手牌 / 商店 / 作战 / 敌人枪线
 * 这几组就是），那才是「同一块棋盘可以摆在四个位置」。首领准备那几组锚点是**同一排**四个 x
 * （左右视角的差别），它们的位移不是棋盘位置，硬试会把线整体推偏 —— 那几组只试原根。
 *
 * 排序按位移大小，前面先试原根；`legacy` 只是表没读到 / 组里不成矩形时的兜底。
 * 错的那几个候选不会「碰巧」成立：实测它们要么四角在相机背后，要么把棋盘投到屏幕外
 * 几千像素（`.dev/check_arena_candidates.mjs` 里七拍实机位姿，每个位姿都只有唯一一个通过）。
 */
export function arenaCandidates(view: CameraView): ArenaCandidate[] {
  const out: ArenaCandidate[] = [{ dx: 0, dy: 0, from: "base" }];
  /** 表里的锚点是 f32，减出来会带 3.8e-7 这种尾数：日志与去重都按 1e-3 抹平 */
  const r = (v: number) => Math.round(v * 1000) / 1000;
  const push = (dx: number, dy: number, from: ArenaCandidate["from"]) => {
    if (out.some((c) => Math.abs(c.dx - dx) < 0.5 && Math.abs(c.dy - dy) < 0.5)) return;
    out.push({ dx, dy, from });
  };
  const anchors = view.anchors ?? [];
  const xs = [...new Set(anchors.map((a) => r(a[0])))];
  const ys = [...new Set(anchors.map((a) => r(a[1])))];
  if (xs.length === 2 && ys.length === 2) {
    const minX = Math.min(...xs);
    const minY = Math.min(...ys);
    for (const a of anchors) push(r(a[0] - minX), r(a[1] - minY), "anchor");
  }
  // 兜底：表没读到 / 这一组不成矩形时，至少还有 ADR-0126 那条世界平移（对角线那一格）。
  push(CAMERA_ARENA_SHIFT[0], CAMERA_ARENA_SHIFT[1], "legacy");
  return out.sort((a, b) => Math.abs(a.dx) + Math.abs(a.dy) - (Math.abs(b.dx) + Math.abs(b.dy)));
}

/** 场地根：`O = (pos − m_option[posType]) + K + 候选位移`（位移只在 x/y 上） */
function arenaOrigin(view: CameraView, cand: ArenaCandidate): number[] {
  const { pos, option } = view;
  return [
    pos[0] - option[0] + CAMERA_K[0] + cand.dx,
    pos[1] - option[1] + CAMERA_K[1] + cand.dy,
    pos[2] - option[2] + CAMERA_K[2],
  ];
}

/** 同一个场地根下，格 `(col, row)` → 屏幕物理像素；`null` = 算不了（缺表 / 缺客户区 / 点在相机背后）。 */
function projectWithOrigin(
  view: CameraView,
  O: number[],
  col: number,
  row: number,
): [number, number] | null {
  const { pos, quat, client } = view;
  const P = [
    O[0] + col * CAMERA_A[0] + row * CAMERA_B[0],
    O[1] + col * CAMERA_A[1] + row * CAMERA_B[1],
    O[2] + col * CAMERA_A[2] + row * CAMERA_B[2],
  ];
  const R = worldToCamera(quat);
  const d = [P[0] - pos[0], P[1] - pos[1], P[2] - pos[2]];
  const rel = [
    R[0] * d[0] + R[1] * d[1] + R[2] * d[2],
    R[3] * d[0] + R[4] * d[1] + R[5] * d[2],
    R[6] * d[0] + R[7] * d[1] + R[8] * d[2],
  ];
  if (rel[2] <= 1e-6) return null;
  const sx = client[0] / CAMERA_BASE_W;
  const sy = client[1] / CAMERA_BASE_H;
  return [
    (CAMERA_CX + (CAMERA_F * rel[0]) / rel[2]) * sx,
    (CAMERA_CY - (CAMERA_F * rel[1]) / rel[2]) * sy,
  ];
}

/** 棋盘四角（格索引，与 `gridCorners` 一致）。 */
const GRID_CORNERS: [number, number][] = [[0, 0], [8, 0], [8, 4], [0, 4]];

/**
 * 一对「单应 + 它用的场地根」。
 *
 * 为什么要把 `offset` / `corners` 一起带出去（ADR-0194）：覆盖层「点了没反应」这类问题，
 * 事后只能靠一行日志回答「当时用的是哪套根、四角落在屏幕哪儿」。只返回矩阵的话，
 * 这两件事都得回头复算位姿，而位姿是那一刻的、错过就没了。
 */
export interface ProjectedBoard {
  /** 「格 → 归一化客户区」（行主序 9 个数） */
  homography: number[];
  /** 用了哪个候选场地根（日志写 `(dx,dy)` 与来源） */
  cand: ArenaCandidate;
  /** 四角在客户区里的落点（物理像素），顺序左上 / 右上 / 右下 / 左下 */
  corners: [number, number][];
  /** 场地根的世界坐标（格 (0,0) 的位置） */
  origin: number[];
}

/**
 * 一个场地根能不能用：四角都得在相机前面，而且落在「大概在屏幕上」的范围里。
 *
 * 别的候选要么四角在相机背后（`rel.z ≤ 0`），要么把棋盘投到屏幕外几千像素 —— 两种都挡掉，
 * 免得「多试几个」变成「随机挑一套画上去」。范围给到客户区的 ±50%：棋盘贴着边也仍然算成立。
 */
function boardOf(view: CameraView, cand: ArenaCandidate): ProjectedBoard | null {
  const origin = arenaOrigin(view, cand);
  const [w, h] = view.client;
  const corners: [number, number][] = [];
  for (const [col, row] of GRID_CORNERS) {
    const p = projectWithOrigin(view, origin, col, row);
    if (!p) return null;
    if (p[0] < -0.5 * w || p[0] > 1.5 * w || p[1] < -0.5 * h || p[1] > 1.5 * h) return null;
    corners.push(p);
  }
  const src: Pt[] = GRID_CORNERS.map(([col, row]) => ({ x: col, y: row }));
  const dst: Pt[] = corners.map((p) => ({ x: p[0] / w, y: p[1] / h }));
  const homography = solveHomography(src, dst);
  return homography ? { homography, cand, corners, origin } : null;
}

/**
 * 解析投影的完整结果（ADR-0172 / ADR-0194）：按 `arenaCandidates()` 的顺序试，第一个成立的就用。
 *
 * 一个都不成立 → `null`（调用方据此不画并写一行日志）。**不会**回退旧标定、也不会硬画一套错的。
 */
export function modelHomographyDetailed(view: CameraView): ProjectedBoard | null {
  if (!view.option || !view.client) return null;
  for (const cand of arenaCandidates(view)) {
    const board = boardOf(view, cand);
    if (board) return board;
  }
  return null;
}

/**
 * 「格 → 归一化客户区」的单应（行主序 9 个数）；`null` = 这一拍一个场地根都不成立。
 *
 * 覆盖层（ADR-0172）只认这个矩阵：`StageOverlay.vue` 拿它把格坐标铺到游戏画面上。
 * 需要诊断信息（用了哪套根 / 四角落点）时用 `modelHomographyDetailed`。
 */
export function modelHomography(view: CameraView): number[] | null {
  return modelHomographyDetailed(view)?.homography ?? null;
}

/** 格 `(col, row)` → 屏幕物理像素（原场地根口径；诊断 / 测试用）。 */
export function projectGrid(view: CameraView, col: number, row: number): [number, number] | null {
  if (!view.option || !view.client) return null;
  return projectWithOrigin(view, arenaOrigin(view, { dx: 0, dy: 0, from: "base" }), col, row);
}
