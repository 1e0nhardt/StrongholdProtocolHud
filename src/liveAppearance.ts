/**
 * 实况窗外观（ADR-0236 / 0237 / 0238 / 0239）：四级字体的字号 / 文字透明度 / 文字颜色 +
 * 卡片底色 / 不透明度 / 显示方式 + 盟约间隔。纯内核：不碰 DOM / Tauri，只负责默认值、
 * 归一化与 CSS 变量。
 */

export type LiveFontTier = "title" | "main" | "body" | "aux";
export type LiveCardStyle = "filled" | "outline" | "bare";

export interface LiveAppearance {
  /** 四级字号倍率：1 = 当前尺寸（默认） */
  fontScale: Record<LiveFontTier, number>;
  /** 四级文字透明度：1 = 全不透明（默认） */
  textOpacity: Record<LiveFontTier, number>;
  /** 四级文字颜色：`#rrggbb` 或 null（默认 null = 沿用实况窗原配色） */
  textColor: Record<LiveFontTier, string | null>;
  /** 卡片底色，`#rrggbb`（默认 #0a0b0d） */
  cardColor: string;
  /** 底色不透明度 0..1（默认 0.62 = 现状 rgba(10,11,13,.62)） */
  cardOpacity: number;
  /** 薄底 / 线框 / 无底（默认 filled） */
  cardStyle: LiveCardStyle;
  /** 盟约图标的固定间隔（px，行距与列距共用；默认 3） */
  bondGap: number;
}

/** 设置页按这张表画四行，顺序 = 现有实况窗的字体分级（ADR-0236 §3）。 */
export const LIVE_FONT_TIERS: readonly {
  id: LiveFontTier;
  label: string;
  range: string;
}[] = [
  { id: "title", label: "标题", range: "9–10 px · 600" },
  { id: "main", label: "主数值", range: "10–12.5 px · 600–700" },
  { id: "body", label: "正文", range: "9.5–11 px · 400–600" },
  { id: "aux", label: "辅助小字", range: "8–9.5 px · 400–500" },
];

export const LIVE_CARD_STYLES: readonly { id: LiveCardStyle; label: string }[] = [
  { id: "filled", label: "薄底" },
  { id: "outline", label: "线框" },
  { id: "bare", label: "无底" },
];

export const LIVE_FONT_SCALE_MIN = 0.8;
export const LIVE_FONT_SCALE_MAX = 2;
export const LIVE_TEXT_OPACITY_MIN = 0;
export const LIVE_TEXT_OPACITY_MAX = 1;
export const LIVE_CARD_OPACITY_MIN = 0;
export const LIVE_CARD_OPACITY_MAX = 1;
export const LIVE_CARD_COLOR_DEFAULT = "#0a0b0d";
export const LIVE_CARD_OPACITY_DEFAULT = 0.62;
export const LIVE_CARD_STYLE_DEFAULT: LiveCardStyle = "filled";
export const LIVE_BOND_GAP_MIN = 0;
export const LIVE_BOND_GAP_MAX = 20;
export const LIVE_BOND_GAP_DEFAULT = 3;
/** 「原配色」状态下色块显示的当前基准色 / 取色器初值（不写配置）。 */
export const LIVE_FONT_COLOR_FALLBACK: Record<LiveFontTier, string> = {
  title: "#625f58",
  main: "#eae6da",
  body: "#eae6da",
  aux: "#8d8a80",
};

const FONT_DEFAULT: Record<LiveFontTier, number> = {
  title: 1,
  main: 1,
  body: 1,
  aux: 1,
};

/** 全部默认值 = 当前外观（升级后观感不变）。 */
export const LIVE_APPEARANCE_DEFAULT: LiveAppearance = {
  fontScale: { ...FONT_DEFAULT },
  textOpacity: { ...FONT_DEFAULT },
  textColor: { title: null, main: null, body: null, aux: null },
  cardColor: LIVE_CARD_COLOR_DEFAULT,
  cardOpacity: LIVE_CARD_OPACITY_DEFAULT,
  cardStyle: LIVE_CARD_STYLE_DEFAULT,
  bondGap: LIVE_BOND_GAP_DEFAULT,
};

function obj(v: unknown): Record<string, unknown> {
  return typeof v === "object" && v !== null && !Array.isArray(v)
    ? (v as Record<string, unknown>)
    : {};
}

function num(v: unknown, min: number, max: number, fallback: number): number {
  if (typeof v !== "number" || !Number.isFinite(v)) return fallback;
  return Math.min(max, Math.max(min, v));
}

function parsedHex(v: unknown): string | null {
  if (typeof v !== "string") return null;
  const s = v.trim();
  if (/^#[0-9a-f]{6}$/i.test(s)) return s.toLowerCase();
  if (/^#[0-9a-f]{3}$/i.test(s)) {
    return `#${s[1]}${s[1]}${s[2]}${s[2]}${s[3]}${s[3]}`.toLowerCase();
  }
  return null;
}

function hex(v: unknown): string {
  return parsedHex(v) ?? LIVE_CARD_COLOR_DEFAULT;
}

function oneOf<T extends string>(v: unknown, allowed: readonly T[], fallback: T): T {
  return typeof v === "string" && (allowed as readonly string[]).includes(v) ? (v as T) : fallback;
}

/** 把持久化里可能残缺 / 越界 / 乱写的值收成一份可用的外观；缺省一律等于现状。 */
export function normalizeLiveAppearance(raw: unknown): LiveAppearance {
  const src = obj(raw);
  const fs = obj(src.fontScale);
  const to = obj(src.textOpacity);
  const tc = obj(src.textColor);
  const fontScale = {} as Record<LiveFontTier, number>;
  const textOpacity = {} as Record<LiveFontTier, number>;
  const textColor = {} as Record<LiveFontTier, string | null>;
  for (const { id } of LIVE_FONT_TIERS) {
    fontScale[id] = num(
      fs[id],
      LIVE_FONT_SCALE_MIN,
      LIVE_FONT_SCALE_MAX,
      FONT_DEFAULT[id],
    );
    textOpacity[id] = num(
      to[id],
      LIVE_TEXT_OPACITY_MIN,
      LIVE_TEXT_OPACITY_MAX,
      FONT_DEFAULT[id],
    );
    textColor[id] = parsedHex(tc[id]);
  }
  return {
    fontScale,
    textOpacity,
    textColor,
    cardColor: hex(src.cardColor),
    cardOpacity: num(
      src.cardOpacity,
      LIVE_CARD_OPACITY_MIN,
      LIVE_CARD_OPACITY_MAX,
      LIVE_CARD_OPACITY_DEFAULT,
    ),
    cardStyle: oneOf(
      src.cardStyle,
      LIVE_CARD_STYLES.map((s) => s.id),
      LIVE_CARD_STYLE_DEFAULT,
    ),
    bondGap: num(src.bondGap, LIVE_BOND_GAP_MIN, LIVE_BOND_GAP_MAX, LIVE_BOND_GAP_DEFAULT),
  };
}

function rgba(hexColor: string, alpha: number): string {
  const s = hexColor.replace("#", "");
  const r = parseInt(s.slice(0, 2), 16);
  const g = parseInt(s.slice(2, 4), 16);
  const b = parseInt(s.slice(4, 6), 16);
  return `rgba(${r}, ${g}, ${b}, ${Math.round(alpha * 1000) / 1000})`;
}

/** 实况窗根节点绑定的 CSS 自定义属性（ADR-0236 §5）。 */
export function liveAppearanceCssVars(a: LiveAppearance): Record<string, string> {
  const vars: Record<string, string> = {
    "--lv-card-bg": rgba(a.cardColor, a.cardOpacity),
    "--lv-bond-gap": `${Math.round(a.bondGap * 100) / 100}px`,
  };
  for (const { id } of LIVE_FONT_TIERS) {
    vars[`--lv-fs-${id}`] = String(Math.round(a.fontScale[id] * 1000) / 1000);
    vars[`--lv-op-${id}`] = `${Math.round(a.textOpacity[id] * 10000) / 100}%`;
    vars[`--lv-fg-${id}`] = a.textColor[id] ?? "currentColor";
  }
  return vars;
}
