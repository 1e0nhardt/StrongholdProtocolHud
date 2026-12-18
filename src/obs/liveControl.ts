/**
 * 直播中控台（独立软件）的页面控制通道（ADR-0228）。
 *
 * OBS 浏览器源的 URL 带 lcHub / lcClient / lcToken 时才启用：以 WebSocket 连到本机中控台的
 * /ws/control，登记六张实况卡片的折叠状态；收到 command 时只改本页的折叠视图并回 ack。
 * 不带参数时本文件不产生任何连接，页面行为与没有中控台时完全一样。
 *
 * 这里不碰 HUD 数据、配置、Tauri 命令，只复用 HudApp 已有的折叠状态（shut / liveShut）。
 * 中控台地址只接受本机回环的 ws(s) 地址，避免页面被 URL 引到外网。
 */

import { LIVE_CARDS } from "../hudSections";

export interface LiveControlApi {
  /** 六张实况卡片当前是否折起；true = 折起 */
  lcGetLiveFolds(): Record<string, boolean>;
  /** 设置一张卡片的折叠状态；id 不存在时返回 false */
  lcSetLiveFold(id: string, folded: boolean): boolean;
}

type FoldState = "open" | "closed";

interface TargetSpec {
  id: string;
  label: string;
}

interface RemoteCommand {
  type: "command";
  id: string;
  target: string;
  op: string;
  value?: unknown;
}

const TARGETS: readonly TargetSpec[] = LIVE_CARDS.map((c) => ({ id: c.id as string, label: c.title }));
const LOCAL_HOSTS = new Set(["127.0.0.1", "localhost", "::1", "[::1]"]);
const RETRY_MIN = 800;
const RETRY_MAX = 5000;

function loopbackWsUrl(raw: string): string | null {
  let url: URL;
  try {
    url = new URL(raw);
  } catch {
    return null;
  }
  if (url.protocol !== "ws:" && url.protocol !== "wss:") return null;
  if (!LOCAL_HOSTS.has(url.hostname.toLowerCase())) return null;
  url.search = "";
  url.hash = "";
  return url.toString();
}

export function startLiveControl(api: LiveControlApi): () => void {
  const params = new URLSearchParams(window.location.search);
  const rawHub = params.get("lcHub") ?? "";
  const client = params.get("lcClient") ?? "";
  const token = params.get("lcToken") ?? "";
  // 三个参数都不带 = 没接入中控台；不报错、不连接（普通 OBS 浏览器源用法不变）。
  if (!rawHub && !client && !token) return () => {};
  const hub = loopbackWsUrl(rawHub);
  if (!hub || !client || !token) {
    console.warn("[lc] 中控台参数不完整或不是本机 ws 地址，控制通道未启用");
    return () => {};
  }

  let stopped = false;
  let ws: WebSocket | null = null;
  let retryTimer: number | null = null;
  let retryMs = RETRY_MIN;

  function stateOf(id: string): FoldState {
    return api.lcGetLiveFolds()[id] ? "closed" : "open";
  }

  function send(message: unknown): boolean {
    if (!ws || ws.readyState !== WebSocket.OPEN) return false;
    try {
      ws.send(JSON.stringify(message));
      return true;
    } catch {
      return false;
    }
  }

  function ack(msg: { id: unknown; target: unknown }, ok: boolean, state?: FoldState, error?: string): void {
    send({
      type: "ack",
      id: msg.id,
      target: msg.target,
      ok,
      state,
      ...(error ? { error } : {}),
    });
  }

  function handleCommand(msg: RemoteCommand): void {
    const target = TARGETS.find((t) => t.id === msg.target);
    if (!target) {
      ack({ id: msg.id, target: msg.target }, false, undefined, "这个页面没有该控件");
      return;
    }
    let next: FoldState | null = null;
    if (msg.op === "set") {
      next = msg.value === "open" || msg.value === "closed" ? msg.value : null;
    } else if (msg.op === "toggle") {
      next = stateOf(target.id) === "open" ? "closed" : "open";
    }
    if (!next) {
      ack({ id: msg.id, target: msg.target }, false, stateOf(target.id), "命令不合法");
      return;
    }
    const applied = api.lcSetLiveFold(target.id, next === "closed");
    const state = stateOf(target.id);
    ack({ id: msg.id, target: msg.target }, applied && state === next, state, applied ? undefined : "设置失败");
  }

  function scheduleReconnect(): void {
    if (stopped || retryTimer !== null) return;
    const wait = retryMs;
    retryMs = Math.min(Math.round(retryMs * 1.7), RETRY_MAX);
    retryTimer = window.setTimeout(() => {
      retryTimer = null;
      connect();
    }, wait);
  }

  function connect(): void {
    if (stopped || !hub) return;
    const url = new URL(hub);
    url.searchParams.set("token", token);
    url.searchParams.set("client", client);
    let socket: WebSocket;
    try {
      socket = new WebSocket(url.toString());
    } catch {
      scheduleReconnect();
      return;
    }
    ws = socket;
    socket.onopen = () => {
      retryMs = RETRY_MIN;
      socket.send(
        JSON.stringify({
          type: "register",
          protocol: 1,
          role: "page",
          label: "HUD 直播",
          capabilities: TARGETS.map((t) => ({
            target: t.id,
            label: t.label,
            ops: ["set", "toggle"],
            state: stateOf(t.id),
          })),
        }),
      );
    };
    socket.onmessage = (ev) => {
      let msg: unknown;
      try {
        msg = JSON.parse(String(ev.data));
      } catch {
        return;
      }
      if (!msg || typeof msg !== "object") return;
      const data = msg as Partial<RemoteCommand>;
      if (data.type === "command" && typeof data.id === "string" && typeof data.target === "string") {
        handleCommand(data as RemoteCommand);
      }
    };
    socket.onclose = () => {
      if (ws === socket) ws = null;
      scheduleReconnect();
    };
    socket.onerror = () => {
      try {
        socket.close();
      } catch {
        /* 浏览器自己也会走 onclose */
      }
    };
  }

  connect();

  return () => {
    stopped = true;
    if (retryTimer !== null) {
      window.clearTimeout(retryTimer);
      retryTimer = null;
    }
    const socket = ws;
    ws = null;
    try {
      socket?.close();
    } catch {
      /* 忽略关闭失败 */
    }
  };
}
