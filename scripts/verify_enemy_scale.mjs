/**
 * 用 `collect_enemy_stats.mjs` 采到的内存实测四维，验证「模式 × 回合」加成表。
 *
 * 口径：
 *   · 图鉴白值 = `public/data/enemies.json` 的 `enemies[id].levels[0]`（级别 0）；
 *   · 预测 = `scaledStats(白值, enemyScaleOf(modeId, round))` —— **和应用同一份代码、同一套舍入**
 *     （`src/autochessScale.ts`，银行家算法）；
 *   · 实测 = 采样里的 `maxHp` / `atk`（内存 `Attributes.m_cachedData`，含回合加成）。
 *
 * 判据：
 *   · 逐样本「预测 === 实测」的命中率；
 *   · 逐回合的实测倍率**中位数** vs 表值（中位数抗单只特殊敌人 / 悬赏额外倍率的干扰）；
 *   · 偏差 > 1% 的回合单独列出 —— 那才是「表变了」的信号，个位数差 1 先看舍入。
 *
 * 用法：
 *   node scripts/verify_enemy_scale.mjs                     # 读 .dev 下最新一份
 *   node scripts/verify_enemy_scale.mjs .dev/enemy-stats-2026-12-02-15-20-01.jsonl
 *   node scripts/verify_enemy_scale.mjs --json .dev/scale-summary.json
 */

import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { enemyScaleOf, scaledStats } from "../src/autochessScale.ts";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const args = process.argv.slice(2);
const flag = (name) => args.includes(name);
const valueOf = (name, fallback = "") => {
  const i = args.indexOf(name);
  return i >= 0 && args[i + 1] ? args[i + 1] : fallback;
};

const fileArg = args.find((a) => !a.startsWith("--") && /\.jsonl$/i.test(a));
const DEV = path.join(ROOT, ".dev");
// HUD 自动落盘的位置（`memrounds::append_enemy_stats`），优先级高于 `.dev` 里的手动采样。
const APPDATA = process.env.APPDATA || path.join(os.homedir(), "AppData", "Roaming");
const AUTO = path.join(APPDATA, "com.arknights.strongholdhud", "enemy-stats");
const listJsonl = (dir, pattern) =>
  fs.existsSync(dir)
    ? fs
        .readdirSync(dir)
        .filter((f) => pattern.test(f))
        .map((f) => path.join(dir, f))
        .sort((a, b) => fs.statSync(b).mtimeMs - fs.statSync(a).mtimeMs)
    : [];
// 优先 HUD 自动落盘（`memrounds::append_enemy_stats`）；`.dev` 只作手动采集的兜底。
const autoFiles = listJsonl(AUTO, /\.jsonl$/i);
const devFiles = listJsonl(DEV, /^enemy-stats-.*\.jsonl$/i);
const file = fileArg || autoFiles[0] || devFiles[0] || null;

if (!file || !fs.existsSync(file)) {
  console.error(
    `没有采样文件：HUD 打一局会自动写到 ${path.relative(ROOT, AUTO) || AUTO}；` +
      `也可以手动跑 node scripts/collect_enemy_stats.mjs（dev 版 + CDP）`,
  );
  process.exit(1);
}

const enemies = JSON.parse(fs.readFileSync(path.join(ROOT, "public", "data", "enemies.json"), "utf8")).enemies;
const lines = fs
  .readFileSync(file, "utf8")
  .split("\n")
  .filter(Boolean)
  .map((l) => JSON.parse(l));
const metas = lines.filter((l) => l.kind === "meta");
// 自动落盘的行没有 `kind`，有 `enemyId` 就是样本；手动采集的行是 `kind: "sample"`。
const raw = lines.filter((l) => l.enemyId && l.kind !== "meta");
if (!raw.length) {
  console.error(`${file} 里没有样本（只有 meta）`);
  process.exit(1);
}

// 同一局 + round + id 可能被采到多拍（n 在长）；后写的覆盖先写的 —— 取这一回合最后看到的那只。
const byKey = new Map();
for (const s of raw) byKey.set(`${s.seed ?? 0}|${s.round}|${s.enemyId}`, s);
const samples = [...byKey.values()].sort((a, b) => a.round - b.round || a.enemyId.localeCompare(b.enemyId));
const modeId = samples.find((s) => s.modeId)?.modeId || "mode_multi_abyss";

const median = (xs) => {
  if (!xs.length) return NaN;
  const a = [...xs].sort((x, y) => x - y);
  const m = a.length >> 1;
  return a.length % 2 ? a[m] : (a[m - 1] + a[m]) / 2;
};
const pct = (v) => (Number.isFinite(v) ? `${(v * 100).toFixed(2)}%` : "—");

const rows = [];
for (const s of samples) {
  const lv = enemies?.[s.enemyId]?.levels?.[0];
  if (!lv) {
    rows.push({ ...s, missing: true });
    continue;
  }
  const scale = enemyScaleOf(modeId, s.round);
  const pred = scaledStats(lv, scale);
  const hpRatio = s.maxHp / lv.maxHp;
  const atkRatio = s.atk / lv.atk;
  rows.push({
    ...s,
    baseHp: lv.maxHp,
    baseAtk: lv.atk,
    scale,
    pred,
    hitHp: pred ? pred.hp === s.maxHp : false,
    hitAtk: pred ? pred.atk === s.atk : false,
    // ±1：表里的倍率是 6 位小数，游戏是 Q32.32 连乘；同一格差 1 点属正常量化，不是表错。
    hitHp1: pred ? Math.abs(pred.hp - s.maxHp) <= 1 : false,
    hitAtk1: pred ? Math.abs(pred.atk - s.atk) <= 1 : false,
    hpRatio,
    atkRatio,
    // 未缩放对象（预览 / 我方召唤物 / 从不 hp>0 的残留）：白值原样，比值恰为 1.0。
    // actool §12.8 结论三，不能算进倍率统计。
    unscaled: Math.abs(hpRatio - 1) <= 0.005 && Math.abs(atkRatio - 1) <= 0.02,
    tableHp: scale?.hp ?? NaN,
    tableAtk: scale?.atk ?? NaN,
    hpErr: scale ? hpRatio / scale.hp - 1 : NaN,
    atkErr: scale ? atkRatio / scale.atk - 1 : NaN,
  });
}

const unscaled = rows.filter((r) => !r.missing && r.unscaled);
const ok = rows.filter((r) => !r.missing && !r.unscaled);
const rounds = [...new Set(ok.map((r) => r.round))].sort((a, b) => a - b);

console.log(`文件 ${path.relative(ROOT, file)}  ·  mode=${modeId}  ·  样本 ${raw.length} 条（去重 ${samples.length} 条）`);
if (metas[0]?.at) console.log(`采于 ${metas[0].at}`);
console.log();
console.log("round  只数   实测生命    表生命   生命偏差   实测攻击   表攻击   攻击偏差   单条最大");
console.log("-----------------------------------------------------------------------------------------");

const summary = [];
for (const r of rounds) {
  const xs = ok.filter((s) => s.round === r);
  const hpMed = median(xs.map((s) => s.hpRatio));
  const atkMed = median(xs.map((s) => s.atkRatio));
  const tableHp = xs[0]?.tableHp;
  const tableAtk = xs[0]?.tableAtk;
  const hpErr = Number.isFinite(tableHp) ? hpMed / tableHp - 1 : NaN;
  const atkErr = Number.isFinite(tableAtk) ? atkMed / tableAtk - 1 : NaN;
  const maxDev = Math.max(...xs.map((s) => Math.max(Math.abs(s.hpErr || 0), Math.abs(s.atkErr || 0))));
  const nOut = xs.filter((s) => Math.abs(s.hpErr || 0) > 0.01 || Math.abs(s.atkErr || 0) > 0.01).length;
  const cell = (v) => (Number.isFinite(v) ? v.toFixed(4) : "—").padStart(8);
  console.log(
    [
      String(r).padStart(5),
      String(xs.length).padStart(4),
      cell(hpMed),
      cell(tableHp),
      pct(hpErr).padStart(8),
      cell(atkMed),
      cell(tableAtk),
      pct(atkErr).padStart(8),
      pct(maxDev).padStart(8),
    ].join(" "),
  );
  summary.push({ round: r, n: xs.length, hpRatio: hpMed, atkRatio: atkMed, tableHp, tableAtk, hpErr, atkErr, maxDev, nOut });
}

const bad =
  summary.filter((s) => (Number.isFinite(s.hpErr) && Math.abs(s.hpErr) > 0.01) || (Number.isFinite(s.atkErr) && Math.abs(s.atkErr) > 0.01));
const missing = rows.filter((r) => r.missing);
const outSamples = ok.filter((s) => Math.abs(s.hpErr || 0) > 0.01 || Math.abs(s.atkErr || 0) > 0.01);

console.log();
console.log(`逐回合中位数：${rounds.length - bad.length}/${rounds.length} 个回合与表一致（≤1%）；单条 >1% 的样本 ${outSamples.length}/${ok.length} 条`);
if (missing.length) console.log(`图鉴里查不到：${missing.map((m) => m.enemyId).join(" / ")}`);
if (unscaled.length)
  console.log(`未缩放对象（预览 / 召唤物，已排除）：${unscaled.length} 条 —— ${[...new Set(unscaled.map((u) => u.enemyId))].join(" / ")}`);
if (bad.length) {
  console.log(`\n偏差 > 1% 的回合（表可能变了）：`);
  for (const b of bad) console.log(`  R${b.round}  生命 ${pct(b.hpErr)}  攻击 ${pct(b.atkErr)}  （中位数 vs 表）`);
  // 表是累计倍率；`MEASURED_*_FACTORS` 存的是逐回合因子，所以用「本回合累计 ÷ 上一回合累计」反推。
  console.log(`\n反推逐回合因子（实测中位数 ÷ 上一回合中位数，可直接改 MEASURED_*_FACTORS）：`);
  for (const s of summary) {
    // 第 1 回合没有上一拍：累计倍率本身就是这一回合的因子（累计从 1 起乘）。
    const prev =
      s.round === 1 ? { hpRatio: 1, atkRatio: 1, tableHp: 1, tableAtk: 1 } : summary.find((x) => x.round === s.round - 1);
    if (!prev) continue;
    const stepHp = s.hpRatio / prev.hpRatio;
    const stepAtk = s.atkRatio / prev.atkRatio;
    const dev = Math.abs(stepHp / (s.tableHp / prev.tableHp) - 1) > 0.01 || Math.abs(stepAtk / (s.tableAtk / prev.tableAtk) - 1) > 0.01;
    if (!dev) continue;
    console.log(
      `  R${String(s.round).padStart(2)}  生命 ×${stepHp.toFixed(4)}（表 ${(s.tableHp / prev.tableHp).toFixed(4)}）` +
        `  攻击 ×${stepAtk.toFixed(4)}（表 ${(s.tableAtk / prev.tableAtk).toFixed(4)}）`,
    );
  }
} else {
  console.log("\n逐回合中位数与表值一致（≤1%）：多人·终极 的实测表仍然对得上。");
}

// 单条偏大但中位数正常 → 多半是特殊敌人 / 悬赏额外倍率；把偏差最大的几条摊出来人工排除。
const worst = [...ok]
  .sort(
    (a, b) =>
      Math.max(Math.abs(b.hpErr || 0), Math.abs(b.atkErr || 0)) - Math.max(Math.abs(a.hpErr || 0), Math.abs(a.atkErr || 0)),
  )
  .slice(0, 6);
if (worst.length) {
  console.log("\n偏差最大的样本（先排除特殊敌人 / 悬赏额外倍率，再看是否表错）：");
  for (const w of worst) {
    console.log(
      `  R${String(w.round).padStart(2)} ${w.enemyId.padEnd(22)} 生命 ${String(w.maxHp).padStart(7)}（预测 ${w.pred?.hp ?? "—"}，白值 ${w.baseHp}）` +
        ` 攻击 ${String(w.atk).padStart(5)}（预测 ${w.pred?.atk ?? "—"}，白值 ${w.baseAtk}）  生命${pct(w.hpErr)} 攻击${pct(w.atkErr)}`,
    );
  }
}

const outJson = valueOf("--json");
if (outJson) {
  fs.writeFileSync(
    outJson,
    JSON.stringify(
      {
        file: path.relative(ROOT, file),
        modeId,
        samples: ok.length,
        badRounds: bad.map((b) => b.round),
        outSamples: outSamples.length,
        rounds: summary,
      },
      null,
      2,
    ),
  );
  console.log(`\n写出 ${outJson}`);
}

// `--strict` 只看「逐回合中位数是否偏离表 >1%」与「图鉴缺 id」—— ±1 的量化差是正常的，不该让门失败。
if (flag("--strict") && (bad.length || missing.length)) process.exit(1);
