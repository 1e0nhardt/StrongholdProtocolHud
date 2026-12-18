import { shallowRef } from "vue";
import type { HudState, RouteOverlayState } from "../api";
import type { HudRun } from "../hudModel";
import type { LiveRounds, NetState } from "../liveRounds";
import type { Config } from "../types";

/**
 * OBS 浏览器源的运行期桥（ADR-0226）。
 *
 * 页面不经过 Tauri：首屏读 `/api/state`，之后靠 `/api/events` 的 SSE 更新；点进来的
 * `api.*` 调用按命令名落到这里。**只读**：写命令一律空操作，不对 HUD 产生副作用。
 * 分片 rev（live / hudRun / config / fun）不同才向 `HudApp` 重派同名事件。
 */

export interface ObsRevs {
  live: number;
  hudRun: number;
  config: number;
  fun: number;
  /** 抓包那一份（DIY 映射 / 悬赏候选）；页面每 2 s 拉一次 `net_state`，不靠事件 */
  net: number;
}

export interface ObsCoinSample {
  item: string;
  gain: number;
}

export interface ObsState {
  /** 这一次监听的标识：HUD 换了进程（revs 从 0 重来）时靠它重新派发 */
  boot: number;
  revs: ObsRevs;
  live: LiveRounds | null;
  hudRun: HudRun | null;
  config: Partial<Config>;
  fun: { coinSamples: ObsCoinSample[] };
  /** 抓包那一份（已筛过：DIY 映射 + 当前悬赏候选；没有时 null） */
  net: NetState | null;
}

/** 当前直播快照（ObsFun / ObsApp 直接读它） */
export const obsState = shallowRef<ObsState | null>(null);

type Listener = (payload: unknown) => void;
const listeners = new Map<string, Set<Listener>>();

function emit(event: string, payload: unknown): void {
  const set = listeners.get(event);
  if (!set) return;
  for (const l of [...set]) {
    try {
      l(payload);
    } catch (e) {
      // 一个监听器出错不能拖垮其它监听器（与 Tauri 的事件语义一致）
      console.error(`[obs] ${event}`, e);
    }
  }
}

function applyState(next: ObsState): void {
  const prev = obsState.value;
  obsState.value = next;
  if (!prev) return;
  const sameBoot = prev.boot === next.boot;
  const liveChanged = !sameBoot || next.revs.live !== prev.revs.live;
  const runChanged = !sameBoot || next.revs.hudRun !== prev.revs.hudRun;
  const cfgChanged = !sameBoot || next.revs.config !== prev.revs.config;
  if (liveChanged) emit("rounds-update", next.live);
  if (runChanged) emit("hud-run", next.hudRun);
  if (cfgChanged) {
    const c = next.config;
    emit("live-layout", { width: c.liveWidth ?? null, cards: c.liveCards ?? null });
    emit("chess-bonus", c.chessBonus ?? {});
    emit("hotkeys", c.hotkeys ?? null);
  }
}

const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));

function openEvents(): void {
  const es = new EventSource("/api/events");
  es.onmessage = (ev) => {
    try {
      applyState(JSON.parse(ev.data) as ObsState);
    } catch {
      /* 坏帧丢掉，下一条还会来 */
    }
  };
}

let started: Promise<ObsState> | null = null;

/** 拿到第一份状态（HUD 没起来时每秒重试，直到服务可用）。 */
export function ensureState(): Promise<ObsState> {
  if (started) return started;
  started = (async () => {
    let eventsOn = false;
    for (;;) {
      try {
        const res = await fetch("/api/state", { cache: "no-store" });
        if (!res.ok) throw new Error(`HTTP ${res.status}`);
        const s = (await res.json()) as ObsState;
        applyState(s);
        if (!eventsOn) {
          eventsOn = true;
          openEvents();
        }
        return s;
      } catch {
        await sleep(1000);
      }
    }
  })();
  void started;
  return started;
}

// 桥被 import 就把连接拉起来（ObsApp 与 runtime 拿的是同一个模块实例）
void ensureState();

const NET_DUMMY: NetState = {
  running: true,
  bounty: null,
  scene: null,
  stats: {
    frames: 0,
    syncs: 0,
    streams: 0,
    pkts: 0,
    ours: 0,
    lastError: "",
    lastStream: "",
    bound: "",
  },
  port: 0,
  endedAt: 0,
};

const HUD_STATE_DUMMY: HudState = {
  visible: true,
  infoVisible: false,
  liveWanted: true,
  gameRunning: true,
  gameForeground: true,
  selfForeground: false,
  selfFromGame: false,
  hotkeyToggle: true,
  trayOk: true,
};

const OVERLAY_DUMMY: RouteOverlayState = { visible: false, payload: null, rect: null };

/** `api.*` 的 OBS 实现：只读命令返回直播快照，写 / 窗口命令空操作。 */
export async function obsInvoke<T>(cmd: string, _args?: Record<string, unknown>): Promise<T> {
  await ensureState();
  // 不能用 ensureState 第一次解析出来的那份快照：它只代表首屏，后面的 SSE 更新要读最新的
  const state = obsState.value ?? (await ensureState());
  switch (cmd) {
    case "get_config":
      return { ...state.config, hudRun: state.hudRun } as T;
    case "hud_run_snapshot":
      return state.hudRun as T;
    case "rounds_state":
    case "rounds_start":
    case "rounds_stop":
      return state.live as T;
    case "hud_state":
      return HUD_STATE_DUMMY as T;
    case "net_start":
    case "net_stop":
    case "net_state":
      return (state.net ?? NET_DUMMY) as T;
    case "hotkey_state":
      return { toggle: true, shot: true } as T;
    case "show_route_overlay":
    case "hide_route_overlay":
    case "route_overlay_state":
      return OVERLAY_DUMMY as T;
    case "camera_position_type":
    case "camera_pose":
    case "camera_age":
    case "camera_projection_state":
      return null as T;
    default:
      // 写命令（save_* / hud_set_* / drag / resize / log_mark …）与界面用不到的命令：空操作
      return undefined as T;
  }
}

export function obsListen<T>(
  event: string,
  handler: (e: { payload: T }) => void,
): Promise<() => void> {
  const wrapped: Listener = (payload) => handler({ payload: payload as T });
  let set = listeners.get(event);
  if (!set) {
    set = new Set();
    listeners.set(event, set);
  }
  set.add(wrapped);
  void ensureState();
  return Promise.resolve(() => {
    listeners.get(event)?.delete(wrapped);
  });
}
