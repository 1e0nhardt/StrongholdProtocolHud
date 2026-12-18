import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import { listen as tauriListen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";

/**
 * 运行期分流（ADR-0226）：桌面窗口走 Tauri IPC；OBS 浏览器源走本地只读服务的桥。
 *
 * 只有 `obs.html` 会在页面里先置 `window.__SPH_OBS__ = true`。桥是动态 import 的，
 * 桌面端不会把 OBS 那套代码拉进启动路径。`invoke` / `listen` 的形状与 Tauri 一致，
 * `api.ts` 与 `HudApp.vue` 只换 import 来源。
 */
export type UnlistenFn = () => void;

type ObsBridge = typeof import("./obs/bridge");

let bridgePromise: Promise<ObsBridge> | null = null;

/** 当前页面是不是 OBS 浏览器源（`obs.html` 先置的标记）。 */
export function isObsRuntime(): boolean {
  return (window as unknown as { __SPH_OBS__?: boolean }).__SPH_OBS__ === true;
}

const isObs = isObsRuntime;

function obsBridge(): Promise<ObsBridge> {
  return (bridgePromise ??= import("./obs/bridge"));
}

export async function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (isObs()) return (await obsBridge()).obsInvoke<T>(cmd, args);
  return tauriInvoke<T>(cmd, args);
}

export async function listen<T>(
  event: string,
  handler: (e: { payload: T }) => void,
): Promise<UnlistenFn> {
  if (isObs()) return (await obsBridge()).obsListen<T>(event, handler);
  return tauriListen<T>(event, handler);
}

/** 当前窗口 label（OBS 页面按实况窗 `hud` 算）。 */
export function currentWindowLabel(): string {
  if (isObs()) return "hud";
  return getCurrentWindow().label;
}
