// 明日方舟富文本解析（端口自 arknights_tool 的 richText.ts）。
// 支持：<@style>…</> 样式（颜色取自 richTextStyles 的 "<color=#RRGGBB>…"），
//       <$termId>…</> 术语（下划线 + 悬浮释义），
//       <term> 普通术语（去尖括号按普通文本），字面量 "\n" 换行。

export interface RichToken {
  newline: boolean;
  text: string;
  color: string | null; // "#RRGGBB" 或 null（默认色）
  underline: boolean;
  tooltip: string;
}

interface Span {
  color: string | null;
  underline: boolean;
  tooltip: string;
}

function parseColor(tpl: string): string | null {
  const marker = "color=#";
  const p = tpl.indexOf(marker);
  if (p < 0) return null;
  const hex = tpl.slice(p + marker.length, p + marker.length + 6);
  if (!/^[0-9a-fA-F]{6}$/.test(hex)) return null;
  return `#${hex}`;
}

function stripTags(s: string): string {
  let out = "";
  for (let i = 0; i < s.length; ) {
    const c = s[i];
    if (c === "<") {
      const j = s.indexOf(">", i);
      if (j < 0) break;
      i = j + 1;
    } else if (c === "\\" && i + 1 < s.length && s[i + 1] === "n") {
      out += "\n";
      i += 2;
    } else {
      out += c;
      i += 1;
    }
  }
  return out;
}

function termTooltip(terms: Record<string, { description?: string }>, id: string): string {
  const t = terms[id];
  if (t && typeof t.description === "string") return stripTags(t.description);
  return "";
}

export function tokenizeRichText(
  text: string,
  styles: Record<string, string>,
  terms: Record<string, { description?: string }>,
): RichToken[] {
  const out: RichToken[] = [];
  const stack: Span[] = [];
  let cur: Span = { color: null, underline: false, tooltip: "" };
  let buf = "";

  const flush = () => {
    if (buf.length > 0) {
      out.push({ newline: false, text: buf, color: cur.color, underline: cur.underline, tooltip: cur.tooltip });
      buf = "";
    }
  };

  let i = 0;
  const n = text.length;
  while (i < n) {
    const c = text[i];
    if (c === "\\" && i + 1 < n && text[i + 1] === "n") {
      flush();
      out.push({ newline: true, text: "", color: cur.color, underline: cur.underline, tooltip: cur.tooltip });
      i += 2;
      continue;
    }
    if (c === "<") {
      const j = text.indexOf(">", i);
      if (j < 0) {
        buf += text.slice(i);
        break;
      }
      const tag = text.slice(i + 1, j);
      if (tag.startsWith("@")) {
        flush();
        const col = parseColor(styles[tag.slice(1)] ?? "");
        stack.push({ ...cur });
        if (col) cur.color = col;
      } else if (tag.startsWith("$")) {
        flush();
        stack.push({ ...cur });
        cur.underline = true;
        cur.tooltip = termTooltip(terms, tag.slice(1));
      } else if (tag === "/") {
        flush();
        if (stack.length > 0) {
          cur = stack.pop()!;
        }
      } else if (!tag.startsWith("/")) {
        buf += tag;
      }
      i = j + 1;
      continue;
    }
    buf += c;
    i += 1;
  }
  flush();
  return out;
}
