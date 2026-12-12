import { shallowRef } from "vue";

// 卫戍协议 HUD 的**客户端图标**（`scripts/gen_autochess_ui_icons.py` 的产物 + 台账）。
//
// 为什么走台账、不是硬编码一张表：缺图的那 6 个是**合法缺失** —— `ui/autochess` 这个包只解了
// 基础包、没合并热更包（`scripts/fetch_art_assets.ps1` 第 213 行，藏品图标那次踩过同一个坑），
// 所以「这个盟约 / 这个特训类型有没有字形」是个**数据问题**。前端要能「有就画、没有只写文字」，
// 而不是逐个 404 之后才知道（那还会在控制台刷一串红）。
//
// 台账里的每一张要么是**白掩码**（`mask: true`：RGB 全白、alpha = 亮度，前端用 CSS `mask`
// 染成当前文字色，一套图同时能当金色 / 灰色），要么是原色图（类型图标、关闭、橙箭头等）。
export interface HudIcon {
  kind: string;
  key: string;
  file: string;
  /** 白掩码：用 `mask` + `background: currentColor` 渲染；否则用 `<img>` */
  mask: boolean;
}

/** `public/ui/autochess/`（Vite 从 `public/` 直接供） */
const BASE = "ui/autochess";

/**
 * 台账要**响应式**：它是异步读来的，而标题栏那颗 ✕（`<HudIcon kind="action" name="close">`）
 * 在数据加载之前就挂上了 —— 用普通 `let` 的话，`hudIcon()` 读到的 null 会被 computed 永久缓存，
 * 图标就一直不出现（2026-11-29 用户报「退出键的图标怎么没了」）。
 */
const table = shallowRef<Map<string, HudIcon> | null>(null);

const id = (kind: string, key: string) => `${kind}:${key}`;

/**
 * 读一次台账（HUD 启动时调）。
 *
 * 拿不到就留一张空表：所有图标都不画、只写文字 —— 记录板本身照常能用，
 * 不能因为「少一套皮肤」就把整页打成加载失败。
 */
export async function loadHudIcons(): Promise<number> {
  try {
    const res = await fetch(`${BASE}/_manifest.json`);
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    const data = (await res.json()) as { files?: HudIcon[] };
    table.value = new Map((data.files ?? []).map((f) => [id(f.kind, f.key), f]));
    return table.value.size;
  } catch {
    table.value = new Map();
    return 0;
  }
}

interface BondGlyphTune {
  /** 缩放（相对 37px 字形盒；1 = 默认） */
  s?: number;
  /** 平移 px（以字形盒为基准） */
  x?: number;
  y?: number;
}

const bondGlyphs = shallowRef<Record<string, BondGlyphTune> | null>(null);

/**
 * 读「盟约字形逐张微调」表（`scripts/gen_bond_glyph_page.mjs` 的页面导出 → `import_bond_glyphs.mjs` 写入）。
 *
 * 为什么需要它：客户端那 26 张字形是不同设计师画的，裁包围盒 + 统一内容占比之后「几何大小」
 * 已经一致，但**视觉重量**仍不一样（细长的、带放射的、方块的），同样框进去看着就是有大有小。
 * 这种差别只能人眼逐个调，所以走一份手维护的稀疏表。拿不到就全部按默认。
 */
export async function loadBondGlyphs(): Promise<number> {
  try {
    const res = await fetch("data/autochess_bond_glyphs.json");
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    bondGlyphs.value = (await res.json()) as Record<string, BondGlyphTune>;
    return Object.keys(bondGlyphs.value).length;
  } catch {
    bondGlyphs.value = {};
    return 0;
  }
}

/** 某一枚字形的 CSS transform；没调过返回 `undefined`（模板里连 style 都不写）。 */
export function bondGlyphTransform(bondId: string): string | undefined {
  const t = bondGlyphs.value?.[bondId];
  if (!t) return undefined;
  const parts: string[] = [];
  if (t.x || t.y) parts.push(`translate(${(t.x ?? 0).toFixed(1)}px, ${(t.y ?? 0).toFixed(1)}px)`);
  if (t.s && t.s !== 1) parts.push(`scale(${t.s})`);
  return parts.length ? parts.join(" ") : undefined;
}

/** 查一枚图标：`kind` + 数据里自带的贴图名（或固定键）。没有就是 null。 */
export function hudIcon(kind: string, key: string | null | undefined): HudIcon | null {
  if (!key) return null;
  return table.value?.get(id(kind, key)) ?? null;
}

/** 台账里有没有这一枚。模板用它决定「画不画」—— 缺图时连底盘都不画，别留一个空圆忽悠人。 */
export function hasHudIcon(kind: string, key: string | null | undefined): boolean {
  return hudIcon(kind, key) !== null;
}

export function hudIconUrl(icon: HudIcon): string {
  return `${BASE}/${icon.file}`;
}

/** 模式 id → 徽章键（`mode_multi_abyss` → `abyss`）；没有对应图返回 null（HUD 现在只跑绝境）。 */
export function modeIconKey(modeId: string): string | null {
  const tail = modeId.split("_").pop() ?? "";
  if (!["abyss", "hard", "normal", "funny"].includes(tail)) return null;
  return hudIcon("mode", tail) ? tail : null;
}

/** 盟约分组（`core` / `additional`）→ 标题图标键；方舟那两枚是「常驻 / 临时盟约」的旗与星。 */
export function bondGroupIconKey(groupKey: string): string | null {
  if (groupKey === "core") return hudIcon("title", "perm-bond") ? "perm-bond" : null;
  if (groupKey === "additional") return hudIcon("title", "temp-bond") ? "temp-bond" : null;
  return null;
}
