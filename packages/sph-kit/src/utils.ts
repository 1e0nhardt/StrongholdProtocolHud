export function starsString(stars: number): string {
  return "★".repeat(Math.max(0, Math.min(6, stars)));
}

export function starsColor(stars: number): string {
  const map: Record<number, string> = {
    6: "#ff9e38",
    5: "#ffc759",
    4: "#b885f2",
    3: "#6badff",
    2: "#80d180",
  };
  return map[stars] ?? "#b3b3b8";
}

/** 敌人索引（index，如 "1"/"B1"/"Y2"/"YA01"）自然排序：数字按数值、字母+数字按 (前缀, 数值)。 */
export function compareEnemyIndex(a: string, b: string): number {
  return a.localeCompare(b, "en", { numeric: true, sensitivity: "base" });
}

/** 数值格式化：≥1 万显示 “x.x万”，其余四舍五入保留一位小数。缺数据（`null`）写 “—”。 */
export function fmtEnemyNumber(n: number | null | undefined): string {
  if (n === null || n === undefined || !Number.isFinite(n)) return "—";
  return n >= 10000 ? (n / 10000).toFixed(1).replace(/\.0$/, "") + "万" : String(Math.round(n * 10) / 10);
}

/** 去掉敌人名首尾成对的 ASCII 双引号（个别敌人如 "炎佑" 带引号）；中文全角引号保留（如 “萨米的意志”）。 */
export function cleanEnemyName(n: string): string {
  return n.replace(/^"(.*)"$/, "$1");
}
