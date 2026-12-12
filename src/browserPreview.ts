/**
 * 纯浏览器预览（没有 Tauri internals 时）。
 *
 * 根仓那份 35 KB 的 `browserPreview.ts` 会给十个窗口造全套假 internals + demo 数据；
 * HUD 独立之后只需要先回答一件事：**现在是不是在浏览器里**（HudApp 用它决定要不要等
 * `hud-opened` 事件、要不要直接读数据）。
 *
 * 完整的 HUD 预览（假 `get_config` / `rounds_state` / demo 数据）留给后面再补 ——
 * 窗口与命令都齐了之后，照搬根仓那份的 HUD 部分是机械工作。
 */
export function isPreviewRuntime(): boolean {
  return !("__TAURI_INTERNALS__" in window);
}

/** 纯浏览器预览里的窗口 label（`?window=hud-info` 看信息窗，默认实况窗）；拿不到就按实况窗算 */
export function previewLabel(): string {
  try {
    return new URLSearchParams(window.location.search).get("window") ?? "hud";
  } catch {
    return "hud";
  }
}
