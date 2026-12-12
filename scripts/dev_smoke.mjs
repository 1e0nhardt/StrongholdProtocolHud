/**
 * 卫戍 HUD 的冒烟测试（走 WebView2 CDP，不碰界面、不点按钮）。
 *
 * 它验的是**独立 app 之后最容易静默坏掉的那一层**：命令表。
 * 前端 `api.ts` 里那 39 条命令只要有一条没注册 / 名字对不上，页面上就是
 * 「命令不存在」，而单测（verify_hud）只读源码、看不出来。
 *
 * 前置：HUD 以 dev 构建 + 调试口启动（`pnpm hud:app -Cdp`），并且 1430 的 Vite 在跑。
 * 用法：node scripts/dev_hud_smoke.mjs [--port 9222]
 * 退出码：0 = 全部通过；1 = 有失败。
 */
const args = process.argv.slice(2);
const portArg = args.indexOf("--port");
const PORT = portArg >= 0 ? Number(args[portArg + 1]) : Number(process.env.SPH_WEBVIEW_DEBUG_PORT ?? 9222);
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

/** 页面里调一条 Tauri 命令（前端 api.ts 走的就是这个入口） */
const invoke = (cmd, payload = {}) =>
  `window.__TAURI_INTERNALS__.invoke(${JSON.stringify(cmd)}, ${JSON.stringify(payload)})`;

const problems = [];
const notes = [];
function check(name, cond, detail = "") {
  if (cond) notes.push(`ok  ${name}`);
  else problems.push(`${name}${detail ? `（${detail}）` : ""}`);
}

const pages = await listPages().catch(async (e) => {
  // 刚启动时 /json/list 可能还空着，等一会
  await sleep(1500);
  const retry = await listPages().catch(() => null);
  if (retry) return retry;
  console.error(`连不上 CDP :${PORT}（${e.message}）——先用 pnpm hud:app -Cdp 起 HUD`);
  process.exit(1);
});

const target = pages.find((p) => /1430|卫戍 HUD/.test(`${p.url} ${p.title}`));
if (!target) {
  console.error(`CDP 里没找到 HUD 的页面：${pages.map((p) => `${p.title} ${p.url}`).join(" | ")}`);
  process.exit(1);
}

const c = await connect(target);
try {
  // 1) 自检：这是新加的命令，最容易「前端有、Rust 没注册」
  const self = await evaluate(c, invoke("self_check"));
  check("self_check 能调通", !!self, JSON.stringify(self));
  check("self_check 回了版本号", typeof self?.appVersion === "string" && self.appVersion.length > 0);
  // 提权不再进自检（ADR-0182）：清单是 requireAdministrator，能跑到这里的进程一定已提权，
  // 所以 `elevated` 这个字段应该已经没了 —— 留着它反而会让人以为还有「未提权」这一档。
  check("self_check 不再报提权状态（ADR-0182）", !("elevated" in (self ?? {})));
  // 抓包改成进程内之后不再有 python 字段（ADR-0171）；自检只回报采集源与状态
  check("self_check 不再报 python（采集在进程内）", !("python" in (self ?? {})));
  check("self_check 回了抓包状态对象", self && typeof self.net === "object");
  // 赛季闸（ADR-0187）：契约里的 actId 得真的到得了前端；没对局帧时是 unknown（不判）
  check(
    "self_check 回了赛季口径（契约 actId + 观测到的赛季）（ADR-0187）",
    typeof self?.season?.expectedAct === "string" &&
      self.season.expectedAct.startsWith("act") &&
      ["ok", "mismatch", "unknown"].includes(self?.season?.state) &&
      Array.isArray(self?.season?.observedActs) &&
      typeof self?.season?.detail === "string",
    JSON.stringify(self?.season),
  );
  check(
    "self_check 回了构建指纹（ADR-0202）",
    typeof self?.build?.commit === "string" &&
      self.build.commit.length > 0 &&
      typeof self?.build?.time === "string",
    JSON.stringify(self?.build),
  );
  check(
    "self_check 回了显示/隐藏热键的注册状态（穿透那套已删，ADR-0094）",
    typeof self?.hotkeyToggle === "boolean" && self?.hotkeyLock === undefined,
    JSON.stringify({ h: self?.hotkeyToggle, l: self?.hotkeyLock }),
  );
  if (self?.hotkeyToggle === false) {
    notes.push(`note 热键被别的程序占着：Ctrl+Alt+H=${self?.hotkeyToggle}（关掉占用的程序后 HUD 会在 2 s 内自己抢回来）`);
  }

  // 2) 窗口：实况窗 + 信息窗（ADR-0091），各自显隐（ADR-0099）
  const state = await evaluate(c, invoke("hud_state"));
  check(
    "hud_state 能调通（两窗可见性 / 实况窗意图 / 游戏运行·前台·本 HUD / 热键 / 托盘）",
    !!state &&
      typeof state.visible === "boolean" &&
      typeof state.infoVisible === "boolean" &&
      typeof state.liveWanted === "boolean" &&
      typeof state.gameRunning === "boolean" &&
      typeof state.gameForeground === "boolean" &&
      typeof state.selfForeground === "boolean" &&
      typeof state.selfFromGame === "boolean" &&
      typeof state.trayOk === "boolean",
    JSON.stringify(state),
  );
  check("信息窗是可见的（启动就出来，ADR-0099）", state?.infoVisible === true);
  check(
    "实况窗 = 意图 && 游戏开着 && (前台是游戏，或从游戏点过来的本 HUD)（ADR-0099）",
    state?.visible ===
      (state?.liveWanted &&
        state?.gameRunning &&
        (state?.gameForeground || (state?.selfForeground && state?.selfFromGame))),
    JSON.stringify({
      visible: state?.visible,
      wanted: state?.liveWanted,
      running: state?.gameRunning,
      game: state?.gameForeground,
      self: state?.selfForeground,
      fromGame: state?.selfFromGame,
    }),
  );
  check("托盘图标建起来了（「最小化」回来的路，ADR-0099）", state?.trayOk === true);
  // 拖动自绘（ADR-0100）：结束命令能调通；开始命令只认两个窗口 label
  const dragEnd = await evaluate(
    c,
    `window.__TAURI_INTERNALS__.invoke('hud_drag_end').then(() => 'ok').catch((e) => 'ERR ' + e)`,
  );
  check("hud_drag_end 能调通（拖动自绘，ADR-0100）", dragEnd === "ok", String(dragEnd));
  const badDrag = await evaluate(
    c,
    `window.__TAURI_INTERNALS__.invoke('hud_drag', { label: 'nope' }).then(() => 'ok').catch(() => 'ERR')`,
  );
  check("hud_drag 只认 hud / hud-info 两个 label", badDrag === "ERR", String(badDrag));
  check(
    "点击穿透那套已删（ADR-0094）：状态里没有 clickThrough / hotkeyLock，命令也没了",
    state?.clickThrough === undefined && state?.hotkeyLock === undefined,
    JSON.stringify(state),
  );

  const run = await evaluate(c, invoke("hud_run_snapshot"));
  check("hud_run_snapshot 能调通（null 或对象）", run === null || typeof run === "object");

  // 3) 两条输入线的状态命令
  const rounds = await evaluate(c, invoke("rounds_state"));
  check("rounds_state 能调通且有 phase", !!rounds && typeof rounds.phase === "string", rounds?.phase);
  const net = await evaluate(c, invoke("net_state"));
  check("net_state 能调通", !!net && typeof net === "object");

  // 3b) 对局历史（ADR-0065）：列表 + 读一份。**不删、不打开资源管理器**（那两条会动用户的盘）
  const hist = await evaluate(c, invoke("history_list"));
  check(
    "history_list 能调通（dir + matches）",
    !!hist && typeof hist.dir === "string" && Array.isArray(hist.matches),
    JSON.stringify(hist && Object.keys(hist)),
  );
  const matches = hist?.matches ?? [];
  check(
    "历史摘要都是 camelCase，且按开始时间倒序",
    matches.every(
      (m, i) =>
        typeof m.file === "string" &&
        typeof m.startedAt === "number" &&
        m.started_at === undefined &&
        (!i || matches[i - 1].startedAt >= m.startedAt),
    ),
    `${matches.length} 份`,
  );
  if (matches.length) {
    const one = await evaluate(c, invoke("history_get", { file: matches[0].file }));
    check(
      "history_get 能读出整份（records.players 是数组）",
      !!one && typeof one === "object" && Array.isArray(one.records?.players),
      matches[0].file,
    );
  } else {
    notes.push("note 还没有对局记录，history_get 跳过（打完一局再跑一次）");
  }

  // 4) 配置：HUD 自己的 config 必须带 hudRun / hudInfoPos / hudInfoSize 三个键
  //    （信息窗的位置与尺寸由后端落盘、补丁命令都靠它）；旧的布局键必须已经不在了。
  const cfg = await evaluate(c, invoke("get_config"));
  check("get_config 能调通", !!cfg && typeof cfg === "object");
  check(
    "配置里有 hudRun / hudInfoPos / hudInfoSize 三个键",
    cfg && "hudRun" in cfg && "hudInfoPos" in cfg && "hudInfoSize" in cfg,
  );
  check(
    "ADR-0091：hudLayout / hudPanePos / hudWidth 不再进配置",
    cfg && !("hudLayout" in cfg) && !("hudPanePos" in cfg) && !("hudWidth" in cfg),
  );

  // 5) 数据包：前端能 fetch 到 manifest（数据没导出时这里最先炸）
  const manifest = await evaluate(
    c,
    `fetch("manifest.json").then(async (r) => (r.ok ? { ok: true, commit: (await r.json()).sourceCommit } : { ok: false, status: r.status }))`,
  );
  check("数据包 manifest 能读到", manifest?.ok === true, JSON.stringify(manifest));
} finally {
  c.ws.close();
}

console.log("=== 卫戍 HUD 冒烟（CDP）===");
for (const line of notes) console.log("  " + line);
if (problems.length) {
  console.log();
  for (const p of problems) console.log(`  [FAIL] ${p}`);
  console.log(`\n[FAIL] ${problems.length} 项未通过`);
  process.exit(1);
}
console.log(`\n[PASS] ${notes.length} 项断言全部通过`);
