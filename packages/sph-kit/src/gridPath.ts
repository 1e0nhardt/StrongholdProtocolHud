/**
 * 网格寻路的内核（纯函数、无副作用）—— 地图页（卫戍协议）与「关卡信息」页波次播放**共用**。
 *
 * 为什么两份功能共用一份：两边要回答的是同一个问题「敌人从 A 走到 B，走的到底是哪几格」，
 * 而游戏的口径是**在可走格网格上寻路**，不是「两点之间画直线」。口径是 2026-10-02 用户对着
 * 实机核对出来的（`level_act1autochess_04` 上方红门那一关：游戏沿上方横排一路向左、到最左列
 * 再往下，而「下先于左」的尝试顺序会先往下拐一格再走，画出来就是错的）；2026-10-06 又在集成
 * 战略全量上复核（`scripts/audit_is_route_paths.py`，8 项只读上游的独立复算）：按 `passableMask`
 * 建网格逐段寻路，**地面段 0 段走不通**，而直线画法下 **696 条路线（31%）** 穿墙。
 *
 * 调用方只需要给两样东西：**哪些格能站**（谓词）与**哪些格额外当墙**（障碍表）。
 */

/**
 * 邻居尝试顺序（**上 → 左 → 下 → 右**，坐标为地图数组坐标）。
 *
 * 为什么不是直觉的「上下左右」：这条顺序就是游戏里敌人的走法口径，同类走法要选哪条由它决定
 * （两条候选路径常常等长，BFS 只能靠尝试顺序定胜负）。**左必须排在下的前面** ——
 * 2026-10-02 用户实机核对：回合 4（`level_act1autochess_04`）game `(12,10)` 那个**上方红门**
 * 游戏是沿上方横排一路向左、到最左列再往下；旧的「下先于左」会先往下拐一格再走，画出来是错的。
 * **下方红门**（game `(9,10)`，本关 3 条 route）两种顺序结果相同，改动不影响它。
 */
export const WALK_DIR_ORDER: ReadonlyArray<readonly [number, number]> = [
  [-1, 0], // 上
  [0, -1], // 左
  [1, 0], // 下
  [0, 1], // 右
];

/** 一次寻路需要的网格信息。 */
export interface GridPathSpec {
  rows: number;
  cols: number;
  /** 该格能不能站。**起点与终点本身不查这个**（关卡数据给的坐标即使落在墙上也放行）。 */
  walkable: (row: number, col: number) => boolean;
  /**
   * 额外禁止通行的格子（编码 `row * cols + col`）——**手维护的障碍表**：
   * 关卡数据里那些格子是「可走」，实机美术上却摆着箱子/围栏之类的地面障碍，只能人工登记。
   * 起终点本身仍然放行。
   */
  blocked?: ReadonlySet<number>;
}

/** 格子 → 编码（障碍表与内部队列都用它）。 */
export function cellCode(row: number, col: number, cols: number): number {
  return row * cols + col;
}

/**
 * 广度优先搜索：返回 `start → … → end` 的**格子序列**（含两端）；不可达返回 null。
 *
 * 返回的序列每步都是 4 邻相接的一格，所以它同时就是「画线要连的点」与「走了几步」。
 */
export function bfsGridPath(
  spec: GridPathSpec,
  start: readonly [number, number],
  end: readonly [number, number],
): [number, number][] | null {
  const R = spec.rows;
  const C = spec.cols;
  const [sr, sc] = start;
  const [er, ec] = end;
  if (sr < 0 || sr >= R || sc < 0 || sc >= C || er < 0 || er >= R || ec < 0 || ec >= C) return null;

  const prev = new Int32Array(R * C).fill(-1);
  const queue: number[] = [sr * C + sc];
  prev[sr * C + sc] = sr * C + sc; // self
  let head = 0;
  let found = false;
  while (head < queue.length && !found) {
    const cur = queue[head++];
    const r = Math.floor(cur / C);
    const c = cur % C;
    if (r === er && c === ec) {
      found = true;
      break;
    }
    for (const [dr, dc] of WALK_DIR_ORDER) {
      const nr = r + dr;
      const nc = c + dc;
      if (nr < 0 || nr >= R || nc < 0 || nc >= C) continue;
      if (prev[nr * C + nc] !== -1) continue;
      if (spec.blocked?.has(nr * C + nc)) continue; // 障碍格：当成墙（起终点另算）
      if (nr === er && nc === ec) {
        prev[nr * C + nc] = cur;
        found = true;
        break;
      }
      if (!spec.walkable(nr, nc)) continue;
      prev[nr * C + nc] = cur;
      queue.push(nr * C + nc);
    }
  }
  if (!found) return null;

  const path: [number, number][] = [];
  let cur = er * C + ec;
  while (true) {
    path.push([Math.floor(cur / C), cur % C]);
    const p = prev[cur];
    if (p === cur) break;
    cur = p;
  }
  path.reverse();
  return path;
}
