import { createApp } from "vue";
import "../style.css";
import "./obs.css";
import ObsApp from "./ObsApp.vue";

/**
 * OBS 浏览器源的入口（ADR-0226）。
 *
 * 与桌面窗口的 `main.ts` 分开：不读窗口 label、不挂桌面看门狗，也不经过 Tauri 命令。
 * `data-window="hud"` 让 `style.css` 把页面背景切成透明（与实况窗同一档）；
 * `data-obs` 是给直播样式用的标记。
 */
document.documentElement.dataset.window = "hud";
document.documentElement.dataset.obs = "1";

createApp(ObsApp).mount("#app");
