import { createApp, type Component } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { isPreviewRuntime, previewLabel } from "./browserPreview";
import "./style.css";

/**
 * 三个窗口共用同一份前端产物，按窗口 label 决定挂载哪个根组件（ADR-0091）：
 * `hud`（实况窗：游戏状态 / 盟约 / 悬赏）与 `hud-info`（信息窗：敌人图鉴 / 棋子图鉴 /
 * 对局记录 / 内存转储）挂 `HudApp.vue`，由它按 label 切成只看自己那一组；
 * `hud-overlay`（游戏画面路线覆盖层，ADR-0071）挂 `StageOverlay.vue`。
 */
function currentLabel(): string {
  if (isPreviewRuntime()) return previewLabel();
  try {
    return getCurrentWindow().label;
  } catch {
    // 连假 internals 都没有时按实况窗处理
    return "hud";
  }
}

const label = currentLabel();
document.documentElement.dataset.window = label;
if (isPreviewRuntime()) document.documentElement.dataset.previewHud = "1";

// ---- 错误兜底（ADR-0185）----
//
// 窗口是透明 / 无边框的：前端一抛异常，用户看到的是「一块什么都没有的透明窗」，
// 而且 `app.log` 里一个字都没有 —— 这是上线后最难查的一类故障。三条线都要接：
// ① Vue 的渲染 / 生命周期错误（errorHandler）；② 没人 await 的 Promise；③ window.onerror。

/**
 * 写一行日志（`log_mark` 走的就是被兜底的那条 IPC，所以它自己出错也必须咽掉）。
 *
 * **不做「正在写就跳过」那种重入保护**：两条错误可能在同一个 tick 里连着来
 * （一次同步抛错 + 一次 Promise 拒绝），跳过就正好把后一条丢了 —— 2026-12-12 实测踩到。
 * 防递归靠这里的 `try/catch`：`invoke` 同步抛错被吃掉，不会再把错误抛回事件处理器；
 * 异步失败由 `.catch` 咽掉。同一条错误的重复由 `seen` 那层限流挡。
 */
function safeLog(msg: string) {
  try {
    void invoke("log_mark", { msg }).catch(() => {});
  } catch {
    // 连 invoke 都调不起来：这条日志没法落地，但不能再抛回去
  }
}

/** 一条错误压成一行（太长没意义，日志是给人扫的） */
function describe(err: unknown): string {
  if (err instanceof Error) {
    const where = (err.stack ?? "").split("\n")[1]?.trim() ?? "";
    return `${err.name}: ${err.message}${where ? ` @ ${where}` : ""}`.slice(0, 300);
  }
  if (typeof err === "string") return err.slice(0, 300);
  try {
    return JSON.stringify(err).slice(0, 300);
  } catch {
    return String(err).slice(0, 300);
  }
}

/** 兜底提示：挂不上 / 反复出错时亮一块，别留一张透明窗 */
function showFallback(text: string) {
  try {
    if (document.getElementById("sph-fallback")) return;
    const el = document.createElement("div");
    el.id = "sph-fallback";
    el.textContent = text;
    el.setAttribute(
      "style",
      "position:fixed;inset:0;display:flex;align-items:center;justify-content:center;" +
        "padding:12px;box-sizing:border-box;background:rgba(12,13,16,0.92);color:#eae6da;" +
        "font:12px/1.6 system-ui,-apple-system,'Segoe UI',sans-serif;letter-spacing:0.04em;" +
        "text-align:center;z-index:2147483647;",
    );
    document.body.appendChild(el);
  } catch {
    // 连 DOM 都动不了就算了：日志那一条已经写了
  }
}

/** 同一条错误第一次写、之后每 50 次写一行；10 s 内反复出错就亮兜底 */
const seen = new Map<string, number>();
let stormFrom = 0;
let stormCount = 0;
function reportError(kind: string, err: unknown) {
  const msg = describe(err);
  const key = `${kind}:${msg}`;
  const n = (seen.get(key) ?? 0) + 1;
  seen.set(key, n);
  if (n === 1 || n % 50 === 0) safeLog(`[ui] ${kind} label=${label} ×${n} ${msg}`);

  const now = Date.now();
  if (!stormFrom || now - stormFrom > 10_000) {
    stormFrom = now;
    stormCount = 0;
  }
  stormCount += 1;
  // 10 秒内第三次 = 界面大概率已经废了
  if (stormCount >= 3) showFallback(`界面渲染异常 · ${label}`);
}

window.addEventListener("error", (e) => reportError("error", e.error ?? e.message));
window.addEventListener("unhandledrejection", (e) => reportError("promise", e.reason));

/** 诊断用：证明这一窗的前端 JS 真的跑起来了（页面加载完却没有这行 = 入口没执行） */
safeLog(`entry boot label=${label}`);

/**
 * ⚠️ 每个 `import()` 必须各占一处独立表达式（这里是对象字面量的三个属性）。
 * 合并成三元 / if 链时，压缩器只保留最后一个分支的依赖表 —— 其余窗口的组件 CSS
 * 永远不会被请求，表现为「窗口在、但一个像素都不画」（根仓 ADR-0013）。
 */
const rootLoaders: Record<string, () => Promise<{ default: Component }>> = {
  hud: () => import("./components/HudApp.vue"),
  "hud-info": () => import("./components/HudApp.vue"),
  // 游戏画面上的路线覆盖层（ADR-0071）：它只画线，不参与两个记录板窗口的任何一块
  "hud-overlay": () => import("./components/StageOverlay.vue"),
};

const loadRoot = rootLoaders[label] ?? rootLoaders.hud;

loadRoot()
  .then(({ default: Root }) => {
    const app = createApp(Root);
    app.config.errorHandler = (err, _instance, info) => reportError(`render(${info})`, err);
    app.mount("#app");
    // `index.html` 的看门狗看这一格：有值 = 入口跑完了（"failed" 也说明它跑过）
    document.documentElement.dataset.booted = "1";
    safeLog(`entry mounted label=${label}`);
    // 自检胶囊不在这里挂：它是 `HudApp.vue` 信息窗标题栏里的一个子组件，
    // 实况窗不渲染它 —— 失败原因看信息窗那颗就够了。
  })
  .catch((e) => {
    // 前端起不来时至少把原因写进 app.log，并亮一块兜底（否则只能看到一个透明窗口）
    reportError("load", e);
    document.documentElement.dataset.booted = "failed";
    showFallback(`界面没有渲染出来 · ${label}`);
  });
