// 文本清洗与模糊匹配：`cleanName` 剥掉标点（含中黑点「・」）、空白与圈号，只留假名 / 汉字 /
// 字母 / 数字；`similarity` 算归一化编辑距离（0~1）。
//
// 唯一消费者是 `src/bountyModel.ts`（悬赏候选的整句对拍）。HUD 不抓帧、不做 OCR ——
// 候选来自抓包 `302.specialPreparation`（ADR-0061），这几个函数只处理已经在手的字符串。

/** OCR 文字条：整帧比例坐标（与 `api.ts::OcrTextItem` 同口径）。 */
export interface OcrText {
  text: string;
  /** 文本框中心（整帧比例 0~1） */
  cx: number;
  cy: number;
  /** 文本框宽 / 高（整帧比例） */
  w: number;
  h: number;
  score?: number;
  /** 按区服收窄改写过时，不收窄会读成什么（ADR-0021；判定完全不看它） */
  unmasked?: string;
}

/**
 * 清洗文本：去掉标点、空白、圈号、**中黑点**，只留假名 / 汉字 / 字母 / 数字。
 *
 * 中黑点必须去掉：标签是「特训敌人・元素」，去掉前缀之后剩下的类型词是「・元素」，
 * 那个点会**凭空多算一个编辑距离**（相似度从 0.67 掉到 0.5，正好卡在门槛上）。
 * `ー`（长音符）必须留 —— 清洗规则不按区服分叉。
 */
export function cleanName(text: string): string {
  return text.normalize("NFKC").replace(/[^\u3041-\u3096\u30a1-\u30fa\u30fc\u3400-\u9fff\u3005a-zA-Z0-9]/g, "");
}

/** 归一化编辑距离相似度（0~1，1 = 完全相同）。 */
export function similarity(a: string, b: string): number {
  const A = a.trim();
  const B = b.trim();
  if (!A || !B) return 0;
  if (A === B) return 1;
  const m = A.length;
  const n = B.length;
  const prev = new Array<number>(n + 1);
  const cur = new Array<number>(n + 1);
  for (let j = 0; j <= n; j++) prev[j] = j;
  for (let i = 1; i <= m; i++) {
    cur[0] = i;
    for (let j = 1; j <= n; j++) {
      cur[j] = Math.min(prev[j] + 1, cur[j - 1] + 1, prev[j - 1] + (A[i - 1] === B[j - 1] ? 0 : 1));
    }
    for (let j = 0; j <= n; j++) prev[j] = cur[j];
  }
  return 1 - prev[n] / Math.max(m, n);
}
