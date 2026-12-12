// 透视单应变换（homography）：由 ≥4 组「网格坐标 → 截图像素」点对求解 3×3 矩阵，并应用到坐标。
// 用于把路线（19×21 网格坐标）叠加到「实际地图」截图（900×506 像素）上。

export interface Pt {
  x: number;
  y: number;
}

/** 解 n×n 线性方程组（高斯-约当消元，带部分主元）。 */
function solveLinear(a: number[][], b: number[]): number[] {
  const n = a.length;
  const m = a.map((row, i) => [...row, b[i]]);
  for (let col = 0; col < n; col++) {
    let pivot = col;
    for (let r = col + 1; r < n; r++) {
      if (Math.abs(m[r][col]) > Math.abs(m[pivot][col])) pivot = r;
    }
    [m[col], m[pivot]] = [m[pivot], m[col]];
    const d = m[col][col];
    if (Math.abs(d) < 1e-12) continue;
    for (let c = col; c <= n; c++) m[col][c] /= d;
    for (let r = 0; r < n; r++) {
      if (r === col) continue;
      const f = m[r][col];
      if (Math.abs(f) < 1e-15) continue;
      for (let c = col; c <= n; c++) m[r][c] -= f * m[col][c];
    }
  }
  return m.map((row) => row[n]);
}

/** 由源点→目标点（≥4 组）求解单应矩阵（行主序 9 元素，h22 归一为 1）；失败返回 null。 */
export function solveHomography(src: Pt[], dst: Pt[]): number[] | null {
  if (src.length !== dst.length || src.length < 4) return null;
  const n = src.length;
  const A: number[][] = [];
  const b: number[] = [];
  for (let i = 0; i < n; i++) {
    const { x, y } = src[i];
    const { x: u, y: v } = dst[i];
    A.push([x, y, 1, 0, 0, 0, -x * u, -y * u]);
    b.push(u);
    A.push([0, 0, 0, x, y, 1, -x * v, -y * v]);
    b.push(v);
  }
  // 正规方程 AᵀA h = Aᵀb
  const AtA: number[][] = Array.from({ length: 8 }, () => new Array(8).fill(0));
  const Atb: number[] = new Array(8).fill(0);
  for (let i = 0; i < 2 * n; i++) {
    for (let j = 0; j < 8; j++) {
      Atb[j] += A[i][j] * b[i];
      for (let k = 0; k < 8; k++) AtA[j][k] += A[i][j] * A[i][k];
    }
  }
  const h = solveLinear(AtA, Atb);
  return [h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7], 1];
}

/** 应用单应矩阵（行主序 9 元素）。 */
export function applyHomography(h: number[], p: Pt): Pt {
  const w = h[6] * p.x + h[7] * p.y + h[8];
  const x = (h[0] * p.x + h[1] * p.y + h[2]) / w;
  const y = (h[3] * p.x + h[4] * p.y + h[5]) / w;
  return { x, y };
}
