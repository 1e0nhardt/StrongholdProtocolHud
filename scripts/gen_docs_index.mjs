/**
 * 生成 `docs/README.md`：把每篇文档的标题与开头那句「结论 / 决定」汇成索引。
 *
 * 索引是**生成产物**，不手写 —— 手写的索引一定会落后于文件。
 * 改完文档后跑 `pnpm docs:index`；`pnpm verify` 会检查每篇文档都在索引里。
 *
 * 用法：node scripts/gen_docs_index.mjs [--check]
 */
import fs from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const DOCS = join(ROOT, "docs");
const OUT = join(DOCS, "README.md");
const CHECK = process.argv.includes("--check");

function walk(dir, acc = []) {
  for (const e of fs.readdirSync(dir, { withFileTypes: true }).sort(byCodePoint)) {
    const p = join(dir, e.name);
    if (e.isDirectory()) walk(p, acc);
    else if (e.name.endsWith(".md") && p !== OUT) acc.push(p);
  }
  return acc;
}

/**
 * 按码位排序，**不用 `localeCompare`**：后者跟着系统区域走，中文文件名在 zh-CN（拼音）与
 * en-US（码位）下顺序不同 —— 于是本机生成的索引和 CI 上 `--check` 生成的不是同一份
 * （2026-12-13 干跑踩到，本地永远绿）。索引是生成产物，排序必须与区域无关。
 */
function byCodePoint(a, b) {
  return a.name < b.name ? -1 : a.name > b.name ? 1 : 0;
}

/** 标题与「一句话」：标题取第一个 `# ` 行；一句话取开头那段 `> **结论／决定**：…`。 */
function digest(file) {
  const text = fs.readFileSync(file, "utf8").replace(/^\uFEFF/, "");
  const title = text.match(/^#\s+(.+)$/m)?.[1].trim() ?? relative(DOCS, file);
  const lead = text.match(/^>\s*\*\*(?:结论|决定)\*\*[：:]\s*(.+)$/m)?.[1]?.trim() ?? "";
  const one = lead.replace(/\s+/g, " ").replace(/\|/g, "\\|");
  return { title, lead: one.length > 150 ? `${one.slice(0, 148)}…` : one };
}

const cells = (s) => s || "—";
const rows = (items) =>
  items
    .map(({ rel, title, lead }) => `| [\`${rel}\`](./${rel}) | ${cells(title)} | ${cells(lead)} |`)
    .join("\n");

const files = walk(DOCS).map((p) => ({ rel: relative(DOCS, p).split("\\").join("/"), ...digest(p) }));
const adr = files.filter((f) => f.rel.startsWith("adr/"));
const research = files.filter((f) => f.rel.startsWith("research/") && !f.rel.includes("复刻研究/"));
const domain = files.filter((f) => f.rel.startsWith("research/复刻研究/"));
const guides = files.filter((f) => f.rel.startsWith("guides/"));
const player = files.filter((f) => f.rel.startsWith("player/"));

const section = (name, items) =>
  items.length
    ? `## ${name}\n\n| 文档 | 标题 | 一句话 |\n|---|---|---|\n${rows(items)}\n`
    : "";

// 目录约定按**实际存在的目录**写：取证笔记只在私有仓（ADR-0201），公开仓的索引不该留空目录行
const DIRS = [
  ["adr/", "架构决策（ADR），一条决定一个文件，编号沿用旧仓、只增不重编"],
  ["research/", "事实调研：内存偏移、协议、地图数据、规则口径、第三方取证"],
  ["guides/", "操作手册：实机体检、结构总览、标定、资源提取"],
  ["player/", "**面向玩家**：下载安装、首次运行与权限、常见问题、反馈（发布页直接引用这几篇）"],
  ["research/复刻研究/", "卫戍协议的规则面（回合 / 盟约 / 干员 / 装备 / 敌人 / 战斗 / 结算），用于口径对照，不用于实现"],
].filter(([dir]) => fs.existsSync(join(DOCS, dir)));
const dirTable = `| 目录 | 放什么 |\n|---|---|\n${DIRS.map(([d, what]) => `| \`${d}\` | ${what} |`).join("\n")}`;

const md = `# 文档索引

> **结论**：这里是卫戍 HUD 的规格书 —— 现在的口径、依据与边界。每篇开头那句「结论 / 决定」就是它要回答的问题；细节在正文。开发过程中的试错不在这里。

本索引由 \`scripts/gen_docs_index.mjs\` 生成，改完文档跑 \`pnpm docs:index\` 刷新；\`pnpm verify\` 会检查每篇文档都已登记。

## 目录约定

${dirTable}

${section("ADR —— 架构决策", adr)}
${section("research —— 事实调研", research)}
${section("guides —— 操作手册", guides)}
${section("player —— 面向玩家", player)}
${section("research/复刻研究 —— 规则对照", domain)}
## 来源与边界

- HUD 的文档从旧仓 \`arknights_actool\` 迁入并按本仓口径重写；面板与数据管线的文档仍留在旧仓 \`docs/\`。
- 代码注释里的 \`docs/adr/00xx §N\` 引用指的就是本目录的文件，章节编号与旧仓一致、未重排。
- 大体积取证资产（\`dump.cs\`、美术素材、第三方 clone）不入库，见旧仓 \`docs/research/本地取证资产索引.md\`。
`;

if (CHECK) {
  const old = fs.existsSync(OUT) ? fs.readFileSync(OUT, "utf8") : "";
  if (old !== md) {
    console.error("[FAIL] docs/README.md 落后于文档树，跑 pnpm docs:index");
    process.exit(1);
  }
  console.log(`[ok] docs/README.md 与 ${files.length} 篇文档一致`);
} else {
  fs.writeFileSync(OUT, md, "utf8");
  console.log(`[ok] 已写 docs/README.md（${files.length} 篇）`);
}
