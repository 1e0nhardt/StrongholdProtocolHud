/**
 * 敌人数值「现场盯拍」（CDP）：把本回合内存实测的四维实时摊出来。
 *
 * **正常采集不需要这个脚本**：HUD 启动就会自动起采样线程，战斗里把样本写到
 * `%APPDATA%\com.arknights.strongholdhud\enemy-stats\match-<seed>.jsonl`（ADR-0058 §11）；
 * 对表用 `scripts/verify_enemy_scale.mjs` 读那份就行。这里只留作「当场看每一拍」的诊断口。
 *
 * 前置：HUD 是 **dev 构建 + 调试口**（`pnpm app:cdp`，会自动拉起 1430 的 Vite 并请求 UAC），
 *       且游戏在作战 / 联防 / BOSS 阶段。
 *
 * 用法：
 *   node scripts/collect_enemy_stats.mjs                 # 一直采到 Ctrl+C
 *   node scripts/collect_enemy_stats.mjs --seconds 3600  # 最多 1 小时
 *   node scripts/collect_enemy_stats.mjs --out .dev/my.jsonl
 */

import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const DEV = path.join(ROOT, ".dev");

const args = process.argv.slice(2);
const argOf = (name, fallback) => {
  const i = args.indexOf(name);
  return i >= 0 && args[i + 1] ? args[i + 1] : fallback;
};
const PORT = Number(argOf("--port", process.env.SPH_WEBVIEW_DEBUG_PORT ?? 9222));
const SECONDS = Number(argOf("--seconds", 0));
const POLL_MS = Number(argOf("--poll", 2500));
const OUT =
  argOf("--out", "") ||
  path.join(DEV, `enemy-stats-${new Date().toISOString().replace(/[:T]/g, "-").slice(0, 19)}.jsonl`);

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function listPages() {
  const res = await fetch(`http://127.0.0.1:${PORT}/json/list`);
  if (!res.ok) throw new Error(`CDP 列表 HTTP ${res.status}`);
  return res.json();
}

async function connect(target) {
  const ws = new WebSocket(target.webSocketDebuggerUrl);
  const c = { ws, id: 0, pending: new Map() };
  ws.addEventListener("message", (ev) => {
    const m = JSON.parse(ev.data);
    const p = c.pending.get(m.id);
    if (!p) return;
    c.pending.delete(m.id);
    m.error ? p.reject(new Error(JSON.stringify(m.error))) : p.resolve(m.result);
  });
  await new Promise((res, rej) => {
    ws.addEventListener("open", res, { once: true });
    ws.addEventListener("error", rej, { once: true });
  });
  return c;
}

async function evaluate(c, expression) {
  const p = new Promise((resolve, reject) => {
    const id = ++c.id;
    c.pending.set(id, { resolve, reject });
    c.ws.send(
      JSON.stringify({
        id,
        method: "Runtime.evaluate",
        params: { expression, returnByValue: true, awaitPromise: true },
      }),
    );
  });
  const r = await p;
  if (r.exceptionDetails) throw new Error(r.exceptionDetails.text ?? "页面里抛异常了");
  return r.result?.value;
}

const invoke = (cmd, payload = {}) =>
  `window.__TAURI_INTERNALS__.invoke(${JSON.stringify(cmd)}, ${JSON.stringify(payload)})`;

const hhmmss = () => new Date().toTimeString().slice(0, 8);

const pages = await listPages().catch(async () => {
  await sleep(1500);
  return listPages().catch(() => null);
});
if (!pages) {
  console.error(`连不上 CDP :${PORT} —— 先用 pnpm app:cdp 起 dev 版 HUD（会自动拉 Vite + UAC）`);
  process.exit(1);
}
const target = pages.find((p) => /1430|卫戍 HUD/.test(`${p.url} ${p.title}`));
if (!target) {
  console.error(`CDP 里没找到 HUD 页面：${pages.map((p) => `${p.title} ${p.url}`).join(" | ")}`);
  process.exit(1);
}

fs.mkdirSync(path.dirname(OUT), { recursive: true });
const fh = fs.createWriteStream(OUT, { flags: "a" });

let samples = 0;
const lastOf = new Map(); // round|enemyId → "maxHp/atk/n"
const meta = {
  kind: "meta",
  at: hhmmss(),
  startedAt: Math.floor(Date.now() / 1000),
  port: PORT,
  target: target.url,
  note: "内存实测四维（ADR-0058）；每拍去重，同 round+id 只留最后一拍",
};
fh.write(JSON.stringify(meta) + "\n");

const c = await connect(target);
let stopping = false;
const stop = () => {
  if (stopping) return;
  stopping = true;
  try {
    c.ws.close();
  } catch {
    /* 已经断了 */
  }
  fh.end(() => {
    console.log(`\n结束：${samples} 条样本 → ${OUT}`);
    process.exit(0);
  });
};
process.on("SIGINT", stop);
process.on("SIGTERM", stop);

// dev 版 HudApp 挂载时会自己调一次；这里再调一次是幂等的（Rust 侧 `swap(true)` 直接返回），
// 也方便「HUD 起来时还没进游戏、后来才开」的场景。
try {
  await evaluate(c, invoke("enemy_stats_start"));
  console.log("采样线程已开（enemy_stats_start）");
} catch (e) {
  console.warn(`enemy_stats_start 没调通：${e.message}（发行版没有这条 DEV 链路，请用 pnpm app:cdp）`);
}

console.log(`盯 :${PORT} · 每 ${POLL_MS} ms 读一次 · 写 ${OUT}`);
const t0 = Date.now();
let lastHint = Date.now();

while (!SECONDS || (Date.now() - t0) / 1000 < SECONDS) {
  let st;
  try {
    st = await evaluate(c, invoke("rounds_state"));
  } catch (e) {
    console.warn(`rounds_state 失败：${e.message}`);
    await sleep(POLL_MS);
    continue;
  }
  const round = st?.enemyStatsRound ?? st?.status?.round ?? 0;
  const modeId = st?.scene?.modeId ?? st?.netScene?.modeId ?? "";
  const phase = st?.phase ?? "";
  const list = Array.isArray(st?.enemyStats) ? st.enemyStats : [];

  for (const s of list) {
    if (!s || !s.enemyId) continue;
    const key = `${round}|${s.enemyId}`;
    const sig = `${s.maxHp}/${s.atk}/${s.n}`;
    if (lastOf.get(key) === sig) continue;
    lastOf.set(key, sig);
    const row = {
      kind: "sample",
      t: Math.floor(Date.now() / 1000),
      at: hhmmss(),
      round,
      modeId,
      phase,
      enemyId: s.enemyId,
      maxHp: s.maxHp,
      atk: s.atk,
      def: s.def,
      res: s.res,
      moveSpeed: s.moveSpeed,
      attackSpeed: s.attackSpeed,
      hp: s.hp,
      n: s.n,
    };
    fh.write(JSON.stringify(row) + "\n");
    samples += 1;
    console.log(
      `R${String(round).padStart(2, "0")} ${s.enemyId.padEnd(22)} 生命 ${String(s.maxHp).padStart(7)}  攻击 ${String(
        s.atk,
      ).padStart(5)}  移速 ${String(s.moveSpeed).padStart(5)}  攻速 ${String(s.attackSpeed).padStart(5)}  ×${s.n}`,
    );
  }

  if (!list.length && Date.now() - lastHint > 30000) {
    lastHint = Date.now();
    console.log(
      `（还没有四维：phase=${phase || "?"} round=${round || "?"} —— 确认在作战/联防/BOSS，且 HUD 是 dev 构建）`,
    );
  }
  await sleep(POLL_MS);
}

stop();
