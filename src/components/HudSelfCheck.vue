<script setup lang="ts">
/**
 * 「ⓘ 自检」：回答**为什么 HUD 没数据**。
 *
 * 2026-11-29 独立成 app 之后，用户面对的失败比面板时代多：没装 Python（抓不了包）、
 * 数据包没导出（静态表全空）、抓包被防火墙拦掉。这些事实分散在进程完整性 /
 * 子进程 / netsniff 的 stats 里，前端拿不到，所以由 Rust 的 `self_check` 汇总。
 *
 * **提权不在这一页**（ADR-0182）：清单是 `requireAdministrator`，双击就由 Windows 弹 UAC，
 * 拒绝就直接退出 —— 能看见这一页的进程一定已经提权，所以既没有「未提权」这一行，
 * 也没有「以管理员重启」那颗按钮。
 *
 * 形态（用户 2026-11-29：「把自检挪到标题栏里去，别在界面上挡信息」）：
 * 它是**记录板标题栏里的一颗小胶囊**（`HudApp.vue` 的 `header.hud-head`，浮窗不挂），
 * 点开是挂在标题栏下沿的下拉面板，点面板外面就收起 —— 不再 `fixed` 在窗口左下角，
 * 那颗胶囊原来会压住记录板最下面一行。
 * 面板用 `position: fixed` 而不是 absolute：`.hud` 有 `overflow: hidden`，absolute 会被裁掉；
 * 窗口矮时面板自己滚动（`max-height` + `overflow-y`），所以关掉之前也不会溢出窗口。
 */
import { computed, onMounted, onUnmounted, ref } from "vue";
import { api, type SeasonCheck, type SelfCheck } from "../api";

interface Manifest {
  sourceCommit?: string;
  sourceClientVersion?: string;
  generatedAt?: string;
  counts?: { totalFiles?: number };
}

const rootEl = ref<HTMLElement | null>(null);
const open = ref(false);
const loading = ref(true);
const check = ref<SelfCheck | null>(null);
const manifest = ref<Manifest | null>(null);
const busy = ref(false);
const message = ref("");

/**
 * 父组件推来的**实时赛季口径**（`LiveRounds.season`，ADR-0187）。
 *
 * 面板自己只在挂载 / 1.6 s / 4.5 s 各探一次；换季是在对局中途才被看出来的，那一刻自检不会自己
 * 再探一次 —— 用父组件每拍都新的快照，这一行才跟得上。
 */
const props = defineProps<{ season?: SeasonCheck | null }>();

const netOk = computed(() => Boolean(check.value?.netRunning) && !check.value?.net?.lastError);
/** 全局热键（Win32 RegisterHotKey），不需要 HUD 有焦点；false = 被别的程序占着 */
const hotkeyToggleOk = computed(() => Boolean(check.value?.hotkeyToggle));
/** 版本闸那一档（ADR-0183）：ok / mismatch / no-game / unknown */
const buildState = computed(() => check.value?.gameBuild?.state ?? "unknown");
const buildRow = computed(() => {
  const b = check.value?.gameBuild;
  if (!b) return "?";
  if (b.state === "ok") return `Client ${b.expectedVersion}（指纹一致）`;
  if (b.state === "mismatch") return `本版对应 ${b.expectedVersion}，本机不是这一版`;
  if (b.state === "no-game") return "游戏没开（未校验）";
  return "未校验（指纹读不到）";
});
/** 赛季闸那一档（ADR-0187）：实时快照优先，自检那份兜底 */
const season = computed<SeasonCheck | null>(() => props.season ?? check.value?.season ?? null);
const seasonState = computed(() => season.value?.state ?? "unknown");
const seasonRow = computed(() => {
  const s = season.value;
  if (!s) return "?";
  const expected = s.expectedAct || "?";
  // 不一致时两边都写出来：用户要能看出「数据包是哪一季、这一局是哪一季」
  if (s.state === "mismatch") return `数据包 ${expected} / 这一局 ${s.observedActs.join(" / ")}`;
  if (s.state === "ok") return `${expected}（与数据包同季）`;
  return `${expected}（还没看到对局帧）`;
});
const problems = computed(() => {
  const list: string[] = [];
  // 版本闸（ADR-0183）：客户端换了之后偏移可能已不成立，内存那条线被拦下了
  if (check.value?.gameBuild?.state === "mismatch") list.push("游戏版本变了：内存读取已停");
  // 赛季闸（ADR-0187）：数据包与这一局不同季，跨赛季会重排的表只剩 id
  if (season.value?.state === "mismatch") list.push("数据包与这一局不同季：盟约 / 策略 / 机变 / 悬赏只写 id");
  if (check.value && !netOk.value) list.push("抓包没起来");
  // 入站包被防火墙拦掉时抓包看着在跑、`300` 一个收不到（ADR-0171）
  if (check.value?.netInboundBlocked) list.push("入站包被拦：抓包收不到下行");
  if (check.value && !hotkeyToggleOk.value) list.push("全局热键被别的程序占用");
  // 托盘没建起来时，「最小化」= 藏起来之后只能靠热键叫回来（ADR-0099）
  if (check.value && !check.value.trayOk) list.push("托盘没建起来：最小化之后只能靠 Ctrl+Alt+H");
  return list;
});

/** 实况窗那一行：可见 / 待机（前台是别的程序）/ 关（用户关掉）/ 游戏没开 */
const liveRow = computed(() => {
  const c = check.value;
  if (!c) return "?";
  if (c.visible) return "显示中";
  if (!c.liveWanted) return "关（hud 按钮）";
  if (!c.gameRunning) return "藏着（游戏没开）";
  return "待机（前台是别的程序）";
});

/** 前台那一行：游戏不算唯一判据 —— 从游戏点开信息窗也是「在玩」，从别处点过来就不是 */
const fgRow = computed(() => {
  const c = check.value;
  if (!c) return "?";
  // 独占全屏会盖住 HUD（ADR-0012）：这一格只写状态，后果放在悬停里
  if (c.gameForeground) return c.foregroundFullscreen ? "游戏（独占全屏）" : "游戏";
  if (c.selfForeground) {
    return c.selfFromGame ? "本 HUD（从游戏点过来，看板留着）" : "本 HUD（游戏在后台，看板不出现）";
  }
  return c.gameRunning ? "别的程序（实况窗自动隐藏）" : "游戏没开";
});
/** 「前台」那一行的悬停：独占全屏是唯一会让 HUD 整块消失的合法情况 */
const fgTip = computed(() =>
  check.value?.foregroundFullscreen
    ? "游戏铺满了整个屏幕（独占全屏）：透明置顶窗贴不上去，HUD 会被盖住，改用窗口化 / 无边框即可"
    : "",
);

/**
 * 构建指纹（ADR-0202）：底部一行 `构建 <sha7> · <yyyy-MM-dd>`。
 *
 * 只写事实、不写解释（ADR-0063）：它的用途是让用户拿发布页 / 仓库自己核对这个 exe 的出处，
 * 怎么核在玩家文档里，不在面板里讲。
 */
const buildLine = computed(() => {
  const b = check.value?.build;
  if (!b?.commit) return "";
  return `构建 ${b.commit}${b.time ? ` · ${b.time}` : ""}`;
});

/**
 * 探一次（`quiet` = 不显示「检查中…」，用于开着面板时的静默复判）。
 *
 * `settle` 控制「有问题就摊开」：Rust 在窗口建好**之后**才注册全局热键（`hud.rs::spawn_hotkeys`），
 * 页面常常先跑起来，第一次自检会把「还没注册」读成「被占用」，于是每次启动都假报一条、还把面板
 * 自动摊开。所以首探只填数据，1.6 s 后再探一次（`settle`）才决定要不要摊开。
 */
async function refresh(opts: { quiet?: boolean; settle?: boolean } = {}) {
  const { quiet = false, settle = true } = opts;
  if (!quiet) loading.value = true;
  message.value = "";
  try {
    check.value = await api.selfCheck();
  } catch (e) {
    message.value = `自检失败：${String(e)}`;
  } finally {
    if (!quiet) loading.value = false;
  }
  if (!quiet) {
    try {
      const res = await fetch("manifest.json", { cache: "no-store" });
      if (res.ok) manifest.value = (await res.json()) as Manifest;
    } catch {
      manifest.value = null;
    }
  }
  // 有问题就自动摊开一次（用户第一次启动就该看见原因，而不是等他自己点）
  if (settle && problems.value.length && !open.value) open.value = true;
}

/** 诊断目录名要的时间戳：本地时间 `YYYY-MM-DD-HH-MM-SS`（Rust 侧只留安全字符） */
function stampNow(): string {
  const d = new Date();
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}-${p(d.getHours())}-${p(d.getMinutes())}-${p(d.getSeconds())}`;
}

/** 打开数据目录（ADR-0184）：日志 / 配置 / 战绩都在这一个地方 */
async function openDataDir() {
  message.value = "";
  try {
    const p = await api.openDataDir();
    message.value = `数据目录：${p}`;
  } catch (e) {
    message.value = `打开失败：${String(e)}`;
  }
}

/** 导出诊断包（ADR-0184）：日志 + summary.json，导完在资源管理器里打开 */
async function exportDiag() {
  busy.value = true;
  message.value = "";
  try {
    const p = await api.exportDiagnostics({
      stamp: stampNow(),
      manifest: manifest.value ?? null,
    });
    message.value = `诊断已导出：${p}`;
  } catch (e) {
    message.value = `导出失败：${String(e)}`;
  } finally {
    busy.value = false;
  }
}

/** 点面板外面收起：下拉挂在标题栏下面，看别的地方就该让它让开 */
function onDocDown(e: MouseEvent) {
  if (!open.value) return;
  const t = e.target as Node | null;
  if (t && rootEl.value?.contains(t)) return;
  open.value = false;
}

let probes: number[] = [];

onMounted(() => {
  document.addEventListener("mousedown", onDocDown, true);
  // 启动早期有两件事还没落定：Rust 在窗口建好**之后**才注册热键，抓包线程也是刚起。
  // 所以首探只填数据、不摊开；1.6 s 复判一次（还不摊开，抓包可能正在起）；4.5 s 那次才算数。
  void refresh({ settle: false });
  probes = [
    window.setTimeout(() => void refresh({ quiet: true, settle: false }), 1600),
    window.setTimeout(() => void refresh({ quiet: true }), 4500),
  ];
});
onUnmounted(() => {
  document.removeEventListener("mousedown", onDocDown, true);
  for (const t of probes) window.clearTimeout(t);
});
</script>

<template>
  <div ref="rootEl" class="selfcheck">
    <button
      class="chip"
      :class="{ on: open, bad: problems.length }"
      :title="problems.length ? problems.join(' / ') : '自检：抓包 / 热键 / 数据包'"
      @click="open = !open"
    >
      <span class="dot" :class="problems.length ? 'bad' : 'good'" />自检<span v-if="problems.length">·{{ problems.length }}</span>
    </button>

    <div v-if="open" class="panel">
      <div class="head">
        <span>卫戍 HUD 自检</span>
        <button class="x" title="收起" @click="open = false">✕</button>
      </div>

      <div v-if="loading" class="row">检查中…</div>
      <template v-else>
        <div class="row">
          <span class="k">抓包</span>
          <span class="v" :class="netOk ? 'good' : 'bad'">
            {{ netOk ? `运行中 · 帧 ${check?.net?.frames ?? 0} / 300 ${check?.net?.syncs ?? 0}` : check?.net?.lastError || "未运行" }}
          </span>
        </div>
        <div class="row">
          <span class="k">游戏版本</span>
          <span
            class="v"
            :class="buildState === 'mismatch' ? 'bad' : buildState === 'ok' ? 'good' : ''"
            :title="check?.gameBuild?.detail ?? ''"
          >{{ buildRow }}</span>
        </div>
        <div class="row">
          <span class="k">赛季</span>
          <span
            class="v"
            :class="seasonState === 'mismatch' ? 'bad' : seasonState === 'ok' ? 'good' : ''"
            :title="season?.detail ?? ''"
          >{{ seasonRow }}</span>
        </div>
        <div class="row">
          <span class="k">热键</span>
          <span class="v" :class="hotkeyToggleOk ? 'good' : 'bad'">
            {{
              hotkeyToggleOk
                ? "Ctrl+Alt+H 信息窗 显示/隐藏（全局）"
                : "被占用：Ctrl+Alt+H（关掉占用的程序后会自动抢回）"
            }}
          </span>
        </div>
        <div class="row">
          <span class="k">窗口</span>
          <span class="v">
            信息窗 {{ check?.infoVisible ? "显示中" : "藏着（托盘左键叫回来）" }} · 实况窗 {{ liveRow }}
          </span>
        </div>
        <div class="row">
          <span class="k">前台</span>
          <span class="v" :title="fgTip">{{ fgRow }}</span>
        </div>
        <div class="row">
          <span class="k">托盘</span>
          <span class="v" :class="check?.trayOk ? 'good' : 'bad'">
            {{ check?.trayOk ? "已建（左键切信息窗，右键有 hud / 退出）" : "没建起来：最小化之后只能靠 Ctrl+Alt+H" }}
          </span>
        </div>
        <div class="row">
          <span class="k">数据包</span>
          <span class="v">{{
            manifest
              ? `${manifest.sourceClientVersion ?? "?"} · ${manifest.sourceCommit ?? "?"} · ${manifest.generatedAt ?? ""}`
              : "读不到 manifest"
          }}</span>
        </div>
        <div class="row">
          <span class="k">版本</span>
          <span class="v">{{ check?.appVersion ?? "?" }}</span>
        </div>
        <div class="row">
          <span class="k">运行时</span>
          <span class="v" :title="`WebView2 ${check?.webview2 ?? '?'}`">{{ check?.webview2 ?? "?" }}</span>
        </div>
      </template>

      <div v-if="buildLine" class="build" :title="`构建于 ${check?.build?.time ?? '?'}（UTC）`">{{ buildLine }}</div>

      <div class="actions">
        <button :disabled="busy" @click="refresh()">重新检测</button>
        <button :disabled="busy" @click="exportDiag">导出诊断</button>
        <button :disabled="busy" @click="openDataDir">打开数据目录</button>
      </div>
      <div v-if="message" class="msg">{{ message }}</div>
    </div>
  </div>
</template>

<style scoped>
/* 标题栏里的一颗胶囊：和隔壁「组件」按钮同一套尺寸 / 字距（`--ak-*` 由 `.hud` 给，
   带 fallback 是为了这个组件单独预览时也能看） */
.selfcheck {
  display: inline-flex;
  flex: none;
  align-items: center;
}
.chip {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 2px 7px;
  border: 1px solid var(--ak-line, #2c3440);
  border-radius: 0;
  background: transparent;
  color: var(--ak-dim, #8d8a80);
  font-family: inherit;
  font-size: 11px;
  letter-spacing: 0.06em;
  cursor: pointer;
  transition:
    border-color 0.12s,
    color 0.12s,
    background 0.12s;
}
.chip:hover {
  border-color: var(--ak-gold, #f2b62e);
  color: var(--ak-gold, #f2b62e);
}
.chip.on {
  background: rgba(242, 182, 46, 0.14);
  border-color: var(--ak-gold, #f2b62e);
  color: var(--ak-gold-hi, #ffd75e);
}
/* 有问题：胶囊自己变琥珀色，不点开也看得出「有事」 */
.chip.bad {
  border-color: #7a5a1c;
  color: #d9a83a;
}
.dot {
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--ak-dim-2, #667);
}
.dot.good {
  background: #4caf7d;
}
.dot.bad {
  background: #d07a4a;
}
/* 标题栏下沿的下拉：`fixed` 才逃得开 `.hud` 的 `overflow: hidden`（见文件头注释）。
   宽 = 窗口减两侧内边距，和内容块对齐；窗口矮时自己滚，不伸出窗口。 */
.panel {
  position: fixed;
  top: 36px;
  left: 9px;
  right: 9px;
  z-index: 60;
  max-height: calc(100vh - 44px);
  overflow-y: auto;
  padding: 8px 10px;
  border: 1px solid var(--ak-line-2, #2c3440);
  background: rgba(12, 13, 16, 0.98);
  box-shadow: 0 10px 28px rgba(0, 0, 0, 0.5);
  color: var(--ak-text, #eae6da);
  font-size: 11px;
  line-height: 1.5;
  letter-spacing: 0.02em;
  text-align: left;
  user-select: text;
  cursor: default;
}
.panel::-webkit-scrollbar {
  width: 6px;
}
.panel::-webkit-scrollbar-thumb {
  background: var(--ak-line-2, #3a3a3a);
}
.head {
  display: flex;
  justify-content: space-between;
  align-items: center;
  font-weight: 600;
  letter-spacing: 0.06em;
  margin-bottom: 6px;
  color: var(--ak-text, #eae6da);
}
.x {
  background: none;
  border: none;
  color: var(--ak-dim, #8b97a8);
  font: inherit;
  cursor: pointer;
  padding: 0 2px;
}
.x:hover {
  color: var(--ak-gold, #f2b62e);
}
.row {
  display: flex;
  gap: 8px;
  margin: 2px 0;
}
.k {
  width: 48px;
  flex: none;
  color: var(--ak-dim, #8b97a8);
}
.v {
  flex: 1;
  word-break: break-all;
}
.v.good {
  color: #7bd3a8;
}
.v.bad {
  color: #f0a070;
}
.actions {
  display: flex;
  gap: 6px;
  margin-top: 8px;
  flex-wrap: wrap;
}
.actions button {
  padding: 2px 8px;
  border-radius: 0;
  border: 1px solid var(--ak-line, #33404f);
  background: rgba(26, 27, 30, 0.92);
  color: var(--ak-text, #d5deea);
  font: inherit;
  font-size: 11px;
  letter-spacing: 0.04em;
  cursor: pointer;
}
.actions button:hover:not(:disabled) {
  border-color: var(--ak-gold, #f2b62e);
  color: var(--ak-gold, #f2b62e);
}
.actions button:disabled {
  opacity: 0.5;
  cursor: default;
}
.msg {
  margin-top: 6px;
  color: #f0a070;
}
/* 构建指纹（ADR-0202）：排在行动按钮之上、比正文再淡一档 —— 它给要核对出处的人看，
   不给「日常扫一眼」的人看 */
.build {
  margin-top: 8px;
  color: var(--ak-dim-2, #667);
  font-size: 10px;
  letter-spacing: 0.04em;
}
</style>
