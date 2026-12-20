import { defineConfig } from "vite";
import vue from "@vitejs/plugin-vue";
import { fileURLToPath } from "node:url";

/**
 * 卫戍 HUD（StrongholdProtocolHud）的前端构建配置。
 *
 * 与根仓的 `vite.config.ts` 有两点不同：
 *   · `root` 固定在 `apps/hud`（`index.html` 在这里），产物 `apps/hud/dist`；
 *   · 静态数据在 `apps/hud/public`（由 `pnpm hud:data` 从根仓产物导出，不入库），
 *     所以这个 app 的 `dist` 里只带 HUD 需要的那 ≈40 MB，而不是整份 530 MB 素材。
 *
 * 依赖仍然解析到**仓库根**的 `node_modules`（脚本从根跑：`pnpm hud:dev`）。
 */
export default defineConfig({
  root: fileURLToPath(new URL(".", import.meta.url)),
  // 共享领域层：源码级 alias（不预编译），与 arknights_actool 里的那份同源
  resolve: {
    alias: {
      "@kit": fileURLToPath(new URL("./packages/sph-kit/src", import.meta.url)),
    },
  },
  plugins: [vue()],
  clearScreen: false,
  server: {
    port: 1430,
    strictPort: true,
    watch: {
      // 同根仓：原子保存的临时目录、构建产物、数据包都别挂进 watcher。
      // `.dev/` 是本地草稿（截图 / 着色器试验），里面被占用的图会让 watcher 抛 EBUSY
      // 把整个 Vite 带崩 —— debug HUD 的图标就全断了（2026-12-20 实遇）。
      ignored: [
        "**/.dev/**",
        "**/src-tauri/**",
        "**/*.tmpdir",
        "**/*.tmpdir/**",
        "**/dist/**",
        "**/public/**",
        "**/*.log",
      ],
    },
  },
  build: {
    outDir: "dist",
    emptyOutDir: true,
    // 两个入口（ADR-0226）：桌面窗口的 index.html + OBS 浏览器源的 obs.html。
    // 同一次构建，OBS 页与桌面端共用静态数据包与纯计算模块。
    rollupOptions: {
      input: {
        main: fileURLToPath(new URL("./index.html", import.meta.url)),
        obs: fileURLToPath(new URL("./obs.html", import.meta.url)),
      },
    },
  },
});
