import { reactive } from "vue";
import { api } from "./api";
import type { Config } from "./types";

/**
 * 配置的唯一实例（跨模块实例共享）+ 读写。
 *
 * 为什么挂在 `globalThis` 上（2026-10-02 面板侧实测踩到、这里沿用）：dev 下 Vite 的 HMR
 * 会给模块 URL 加 `?t=`，同一个模块会同时存在多个实例；不同窗口/页面在不同时刻 import 它，
 * 于是设置写进 A 实例、另一个页面读 B 实例。那唯一一份挂在 globalThis 上，谁写谁读都是它。
 *
 * HUD 侧比面板简单：没有干员 box 要迁移，所以只读一次、只写一次（补丁命令另有出口）。
 * `saveConfig` 仍然是补丁命令之外的**整份**写入口，只在「布局/位置」这类 HUD 自己的字段上
 * 由 Rust 的 `save_config` keep 逻辑兜底（见 hud.rs）。
 */
interface StoreState {
  config?: Config;
  loaded?: boolean;
  loading?: Promise<void>;
}

const g = globalThis as typeof globalThis & { __strongholdHudStore?: StoreState };
const S: StoreState = (g.__strongholdHudStore ??= {});

/** 首次运行的默认值：HUD 自己的字段全空（窗口位置 / 尺寸没配过 = 用 Rust 的默认摆法） */
const DEFAULTS: Config = {
  alwaysOnTop: true,
  hudRun: null,
  hudPos: null,
  hudInfoPos: null,
  hudInfoSize: null,
  // 实况窗（ADR-0143）：宽度缺省 320、卡片全显示且默认展开（两个 null = 全用缺省口径）
  liveWidth: null,
  liveCards: null,
  // 全局热键（ADR-0144）：缺省 = 未配置，Rust 与前端各自回落 Ctrl+Alt+H / Ctrl+Alt+S
  hotkeys: null,
  act3StageCalibrations: null,
  chessBonus: null,
  // 记录页我方输出：默认「对领袖」（ADR-0204 §17）
  recordOutputTotal: false,
  // 信息窗退出按钮：默认要二次确认（ADR-0235）
  infoExitConfirm: true,
  // 实况窗外观（ADR-0236）：缺省 = 默认值 = 当前实况窗观感
  liveAppearance: null,
  // OBS 浏览器源（ADR-0226）：默认关闭，端口 17310
  obsEnabled: false,
  obsPort: 17310,
};

export const config: Config = (S.config ??= reactive<Config>({ ...DEFAULTS }));
S.config = config;

/**
 * 读一次配置，冷启动时容忍「Rust 还没 manage 好状态」。
 *
 * 窗口的 webview 在 `Builder::build()` 里就建好、页面立刻开跑，而 `AppState` 是 `setup()`
 * 里才 manage 的 —— 页面比它更早调 `get_config` 会抛 `state not managed for field 'state'`
 * （根仓 2026-11-22 上到 7 个 webview 后实测撞上）。只对这一个错误重试，别的照旧抛。
 */
async function readConfigRetry(): Promise<Config> {
  for (let i = 0; ; i++) {
    try {
      return await api.getConfig();
    } catch (e) {
      if (i >= 12 || !/state not managed/.test(String(e))) throw e;
      await new Promise((r) => setTimeout(r, 120));
    }
  }
}

/** 从后端读一次配置（幂等；已读过再调只是再读一遍并合并进**同一个**对象）。 */
export async function initConfig(): Promise<void> {
  if (S.loading) return S.loading;
  S.loading = (async () => {
    const c = await readConfigRetry();
    Object.assign(config, c);
    S.loaded = true;
  })();
  try {
    await S.loading;
  } finally {
    S.loading = undefined;
  }
}

/** 整份存盘。**没读过就不许写**（默认值写回会抹掉用户的布局与这一局的记录）。 */
export async function saveConfig(): Promise<void> {
  if (!S.loaded) await initConfig();
  await api.saveConfig(JSON.parse(JSON.stringify(config)) as Config);
}
