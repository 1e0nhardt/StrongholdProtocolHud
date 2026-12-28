/**
 * 卫戍 HUD（独立仓）的结构验证：窗口 / 命令面 / 接线 / 自检 / 数据包。
 *
 * 为什么比旧仓那份小：旧仓的 `verify_hud.mjs` 有 300+ 项，其中一半在验「面板与 HUD 共处」
 * 的东西（浮窗与面板窗口的对齐、共享 store、旧配置迁移…）。拆仓之后那些不再成立，
 * 这里只保留**这个 app 自己**的约束。
 *
 * 纯内核（hudOutput / chessIdentity / hudRecords / liveRounds / hudStatus）的行为直接 import
 * 跑 fixture（ADR-0210 / ADR-0211 / ADR-0215）；Rust 内核（snapshot / settlement / memrounds）
 * 的行为由 `cargo test --lib` 守，CI 单独跑。这里的源码正则只留接线、窗口、配置 / 类型、
 * 模板 / CSS 与数据包这些 fixture 表达不了的不变量。
 *
 * 用法：pnpm verify（不依赖 Tauri、不启动应用）
 */
import fs from "node:fs";
import { register } from "node:module";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const read = (...p) => fs.readFileSync(join(ROOT, ...p), "utf8").replace(/^\uFEFF/, "");
const exists = (...p) => fs.existsSync(join(ROOT, ...p));
/**
 * 数据包里的 JSON（`public/`，不入库）：干净检出上没有它，这里统一返回 `null`，
 * 由断言自己决定「这一半先不校」——`SPH_ALLOW_NO_DATA=1` 的 CI 不该因为读不到文件就崩。
 */
const dataJson = (...p) => (exists("public", ...p) ? JSON.parse(read("public", ...p)) : null);

const notes = [];
const problems = [];
function check(name, cond, detail = "") {
  if (cond) notes.push(`ok  ${name}`);
  else problems.push(`${name}${detail ? `（${detail}）` : ""}`);
}

// 纯内核测试的 TS 解析器（ADR-0215）：补齐 `@kit/*` 与无扩展名相对导入。
// Node 22.6+ 能 strip TS 类型；register 之后下面的动态 import 才能穿进 liveRounds / hudStatus 的依赖。
register(new URL("./verify_ts_loader.mjs", import.meta.url));

// 输出投影纯内核（ADR-0210）：行为断言直接 import；不能 import 就直接判红（不静默跳过）
const hudOutput = await import(new URL("../src/hudOutput.ts", import.meta.url).href);
// 棋子身份（ADR-0211）与记录视图：同样硬 import，不能 import 就判红
const chessIdentityKernel = await import(new URL("../src/chessIdentity.ts", import.meta.url).href);
const hudRecordsKernel = await import(new URL("../src/hudRecords.ts", import.meta.url).href);
// 内存快照解释 / 状态块（ADR-0043 / ADR-0044）：liveRounds 链上有 hudModel 与 @kit 值导入，
// 走上面的 verify_ts_loader；不能 import 同样判红，不静默跳过。
const liveRoundsKernel = await import(new URL("../src/liveRounds.ts", import.meta.url).href);
const hudStatusKernel = await import(new URL("../src/hudStatus.ts", import.meta.url).href);
// OBS 浏览器源的趣味数据纯内核（ADR-0226）
const obsFunKernel = await import(new URL("../src/obsFun.ts", import.meta.url).href);
// 实况窗外观的默认值 / 归一化 / CSS 变量（ADR-0236）
const liveAppearanceKernel = await import(new URL("../src/liveAppearance.ts", import.meta.url).href);

// ── 1. 窗口：实况窗 + 信息窗 + 覆盖层（ADR-0091）──
const conf = JSON.parse(read("src-tauri", "tauri.conf.json"));
const windows = conf.app?.windows ?? [];
// 宽度只有两个来源：实况窗 `HUD_WIDTH`（固定）+ 信息窗 `INFO_WIDTH_DEFAULT`（缺省，用户可拖），
// 窗口参数与预览宽度都跟着它们走，这里不写死数字 —— 改一处，谁没跟上就被这条断言抓住。
const hudRs = read("src-tauri", "src", "hud.rs");
const HUD_WIDTH = Number(/pub const HUD_WIDTH: f64 = ([\d.]+);/.exec(hudRs)?.[1]);
const INFO_WIDTH = Number(/pub const INFO_WIDTH_DEFAULT: f64 = ([\d.]+);/.exec(hudRs)?.[1]);
const LABELS = ["hud", "hud-info", "hud-overlay"];
check(
  "三个窗口都在 tauri.conf.json 里，顺序与 label 对得上",
  JSON.stringify(windows.map((w) => w.label)) === JSON.stringify(LABELS),
  windows.map((w) => w.label).join(" / "),
);
const liveConf = windows.find((w) => w.label === "hud") ?? {};
const infoConf = windows.find((w) => w.label === "hud-info") ?? {};
check(
  `实况窗 hud：${HUD_WIDTH} 宽固定（hud.rs::HUD_WIDTH）/ 透明 / 置顶 / 无边框 / 不进任务栏 / 不可缩放 / 不抢焦点 / 初始隐藏`,
  Number.isFinite(HUD_WIDTH) &&
    liveConf.width === HUD_WIDTH &&
    liveConf.resizable === false &&
    liveConf.transparent === true &&
    liveConf.alwaysOnTop === true &&
    liveConf.decorations === false &&
    liveConf.skipTaskbar === true &&
    liveConf.focus === false &&
    liveConf.focusable === false &&
    liveConf.visible === false,
  String(HUD_WIDTH),
);
check(
  `信息窗 hud-info：默认 ${INFO_WIDTH} 宽、可自由缩放、可聚焦（ADR-0091 §5）/ 透明置顶无边框不进任务栏 / 初始隐藏`,
  Number.isFinite(INFO_WIDTH) &&
    infoConf.width === INFO_WIDTH &&
    infoConf.resizable === true &&
    infoConf.focusable === true &&
    infoConf.transparent === true &&
    infoConf.alwaysOnTop === true &&
    infoConf.decorations === false &&
    infoConf.skipTaskbar === true &&
    infoConf.focus === false &&
    infoConf.visible === false,
  JSON.stringify({ w: infoConf.width, r: infoConf.resizable, f: infoConf.focusable }),
);
check(
  "信息窗的最小尺寸与 hud.rs 的夹取下限对得上（拉不小到看不见）",
  infoConf.minWidth === Number(/pub const INFO_WIDTH_MIN: f64 = ([\d.]+);/.exec(hudRs)?.[1]) &&
    infoConf.minHeight === Number(/pub const INFO_HEIGHT_MIN: f64 = ([\d.]+);/.exec(hudRs)?.[1]),
  `${infoConf.minWidth}×${infoConf.minHeight}`,
);
// 游戏画面覆盖层（ADR-0071）：尺寸不等 360，但**其余口径与记录板窗口完全一致** ——
// 尤其 `focusable: false`（点了不把游戏顶下去）与 `visible: false`（启动时不能闪一层透明窗）
const overlayConf = windows.find((w) => w.label === "hud-overlay") ?? {};
check(
  "覆盖层窗口 hud-overlay：透明 / 置顶 / 无边框 / 不进任务栏 / 不抢焦点 / 初始隐藏 / 遮罩尺寸（ADR-0071）",
  overlayConf.transparent === true &&
    overlayConf.alwaysOnTop === true &&
    overlayConf.decorations === false &&
    overlayConf.skipTaskbar === true &&
    overlayConf.focus === false &&
    overlayConf.focusable === false &&
    overlayConf.visible === false &&
    typeof overlayConf.width === "number" &&
    typeof overlayConf.height === "number",
);
check(
  `浏览器预览：实况窗钉 ${HUD_WIDTH}、信息窗钉 ${INFO_WIDTH}（style.css 与 hud.rs 两个宽度常量对拍）`,
  new RegExp(`#app \\{\\s*width: ${HUD_WIDTH}px`).test(read("src", "style.css")) &&
    new RegExp(`data-window="hud-info"\\] #app \\{\\s*width: ${INFO_WIDTH}px`).test(read("src", "style.css")),
);
check(
  "identifier / productName 是独立 app 的（不是面板的）",
  conf.identifier === "com.arknights.strongholdhud" && conf.productName === "StrongholdProtocolHud",
);
check(
  "capabilities 放行了三个窗口",
  JSON.stringify((JSON.parse(read("src-tauri", "capabilities", "default.json")).windows ?? []).sort()) ===
    JSON.stringify([...LABELS].sort()),
);

// ── 2. 前端入口：三条独立 import()（ADR-0013 的压缩器合并坑）──
const mainSrc = read("src", "main.ts");
const loaderBlock = mainSrc.match(/const rootLoaders[^{]*\{([\s\S]*?)\n\};/)?.[1] ?? "";
check(
  "main.ts 里每个 label 各占一处独立 import()：两个记录板窗口 → HudApp.vue，覆盖层 → StageOverlay.vue",
  /"?hud"?\s*:\s*\(\)\s*=>\s*import\("\.\/components\/HudApp\.vue"\)/.test(loaderBlock) &&
    /"?hud-info"?\s*:\s*\(\)\s*=>\s*import\("\.\/components\/HudApp\.vue"\)/.test(loaderBlock) &&
    /"?hud-overlay"?\s*:\s*\(\)\s*=>\s*import\("\.\/components\/StageOverlay\.vue"\)/.test(loaderBlock) &&
    (loaderBlock.match(/=>\s*import\(/g) ?? []).length === 3,
);
// 自检只有一颗，而且**在信息窗标题栏里**（用户 2026-11-29：「把自检挪到标题栏里去，别在界面上挡信息」）：
// 以前它是 main.ts 里另一份 `createApp` 的 fixed 胶囊，压在最左下角、会盖住记录板最后一行。
// 实况窗默认穿透、点不到按钮，所以那颗胶囊只长在不穿透的信息窗上（ADR-0091 §4）。
const hudSrc = read("src", "components", "HudApp.vue");
const headAt = hudSrc.indexOf('<header v-if="!IS_LIVE" class="ia-bar"');
const headEnd = hudSrc.indexOf("</header>", headAt);
const selfAt = hudSrc.indexOf("<HudSelfCheck");
check(
  "自检只有一颗，挂在信息窗应用栏里（实况窗不挂、也不再压在窗口左下角）",
  headAt > 0 && selfAt > headAt && selfAt < headEnd && !/HudSelfCheck/.test(mainSrc),
);

// ── 3. 块的台账与两个窗口的划分（ADR-0091）──
const sectionsSrc = read("src", "hudSections.ts");
// 只认 `HUD_SECTIONS` 那一段里的 id：同一份文件后面还有 `LIVE_CARDS`（ADR-0143）的卡片台账
const sectionsBlock = sectionsSrc.slice(
  sectionsSrc.indexOf("export const HUD_SECTIONS"),
  sectionsSrc.indexOf("export function groupOfLabel"),
);
const ids = [...sectionsBlock.matchAll(/id:\s*"([a-z]+)"/g)].map((m) => m[1]);
const SEVEN = ["status", "bonds", "bounty", "output", "enemies", "chess", "records", "debug"];
const LIVE_IDS = ["status", "bonds", "bounty", "output"];
const INFO_IDS = ["enemies", "chess", "records", "debug"];
const groupOfId = (id) =>
  new RegExp(`id: "${id}"[\\s\\S]{0,240}?group: "(live|info)"`).exec(sectionsSrc)?.[1];
check("台账里有八块，渲染顺序与 id 对得上", JSON.stringify(ids) === JSON.stringify(SEVEN), ids.join(","));
check(
  "八块按 4 / 4 分给实况窗（游戏状态 / 盟约 / 悬赏 / 输出）与信息窗（图鉴 / 记录 / 转储）",
  LIVE_IDS.every((id) => groupOfId(id) === "live") && INFO_IDS.every((id) => groupOfId(id) === "info"),
  SEVEN.map((id) => `${id}=${groupOfId(id)}`).join(" "),
);
check(
  "hud.rs 的两个窗口常量与台账同源；PaneKind / 浮窗 / 收起那一套彻底没了",
  /pub const HUD_LABEL: &str = "hud";/.test(hudRs) &&
    /pub const INFO_LABEL: &str = "hud-info";/.test(hudRs) &&
    /export const HUD_LIVE_LABEL = "hud";/.test(sectionsSrc) &&
    /export const HUD_INFO_LABEL = "hud-info";/.test(sectionsSrc) &&
    !/PaneKind|PANE_LAST_H|PANE_FOLDED|PANE_FOLD_H|reconcile_panes|dock_pane/.test(hudRs),
);
check(
  "每一块都在 HudApp 里由 showsHere(id) 分窗渲染（八块一个不少）",
  SEVEN.every((id) => new RegExp(`showsHere\\('${id}'\\)`).test(hudSrc)),
);
check(
  "信息窗：根元素铺满且自己不滚，滚动在 .ia-body 里（ADR-0092 §2）",
  /\.hud\.info \{[^}]*height: 100%;[^}]*overflow: hidden;/.test(hudSrc) &&
    /\.hud\.info > \.ia-body \{[^}]*overflow-y: auto;/.test(hudSrc) &&
    /\.hud\.info > \.ia-body \{[^}]*scrollbar-gutter: stable;/.test(hudSrc) &&
    // 实况窗里那层只是包了一下悬赏块，不能变成盒子
    /\.hud\.live \.ia-body \{[^}]*display: contents;/.test(hudSrc) &&
    // 应用栏 / Tab / 工具栏是固定行（不是 sticky），否则滚动条一出现就把头部挤窄
    !/\.ia-bar \{[^}]*position: sticky;/.test(hudSrc) &&
    !/\.ia-tabs \{[^}]*position: sticky;/.test(hudSrc) &&
    !/\.ia-tools \{[^}]*position: sticky;/.test(hudSrc) &&
    // 右下角不再画缩放手柄（用户 2026-12-05）：靠窗口自己的边缩放（`resizable: true`）
    !/resize-grip/.test(hudSrc) &&
    !/startResizeDragging/.test(hudSrc),
);
check(
  "信息窗壳层：应用栏 / 分段 Tab / 工具栏 / 内容区（ADR-0092）",
  /class="ia-bar"/.test(hudSrc) &&
    /class="ia-tabs"/.test(hudSrc) &&
    /class="ia-tools"/.test(hudSrc) &&
    /infoTab === 'enemies'/.test(hudSrc) &&
    /infoTab === 'chess'/.test(hudSrc) &&
    /infoTab === 'records'/.test(hudSrc) &&
    /infoTab === 'dump'/.test(hudSrc),
);
check(
  "Tab 台账：三个常驻 + 转储只在开发构建出现（ADR-0092 §3 / 设置不占 Tab，见 ADR-0142）",
  /devOnly: true/.test(hudSrc) &&
    !/\{ id: "settings"/.test(hudSrc) &&
    /filter\(\(t\) => !t\.devOnly \|\| DEV_BUILD\)/.test(hudSrc) &&
    /infoTab === 'dump' && DEV_BUILD/.test(hudSrc),
);
check(
  "筛选条随窗口换行、不做横滚：类型 chips / 等阶都整条可见（ADR-0092 §3）",
  /\.ia-filters \{[^}]*flex-wrap: wrap;/.test(hudSrc) &&
    !/\.ia-filters \{[^}]*overflow-x: auto;/.test(hudSrc) &&
    // 棋子的筛选条在区块顶部，工具栏只留计数与视图切换
    /class="hud-chess ia-section">[\s\S]{0,260}?class="ia-filters"/.test(hudSrc) &&
    // 等阶是胶囊折叠（默认「全部」），chips 摊在它下面
    /等阶 · \{\{ chessTier \? ROMAN_TIER\[chessTier\] : "全部" \}\}/.test(hudSrc) &&
    /class="ia-chip" :class="\{ on: chessTier === 0 \}" @click="chessTier = 0"/.test(hudSrc),
);
check(
  "敌人图鉴类型标签的图标 18px（首领标签用裁切后的 BossGlyph，并下移 1px 与类型图标对齐）",
  /kind="type" :name="t\.icon" :size="18"/.test(hudSrc) &&
    /<BossGlyph class="ia-boss-chip" :kind="runBossHidden \? 'hidden' : 'boss'" :size="16" \/>/.test(hudSrc) &&
    /\.ia-chip :deep\(\.ia-boss-chip\) \{[^}]*top: 1px;/.test(hudSrc),
);
check(
  "图鉴默认网格、列表作切换；两页共用一个视图状态（ADR-0092 §3）",
  /const infoView = ref<"grid" \| "list">\("grid"\)/.test(hudSrc) &&
    /infoView === 'grid'/.test(hudSrc) &&
    /infoView === 'list'/.test(hudSrc),
);
check(
  "应用栏：没有搜索框、没有穿透开关；最小化 / 设置 / 退出只用图标（ADR-0092 §7 / ADR-0094 / ADR-0142）",
  !/class="ia-search"/.test(hudSrc) &&
    !/infoQuery/.test(hudSrc) &&
    !/ia-menu/.test(hudSrc) &&
    // 面板与 ChessDex 都不再接收搜索词
    !/:query="infoQuery"/.test(hudSrc) &&
    // 三枚是**一组**窗口控制（Windows 标题栏那种）：设置 → 最小化 → 退出，只用 svg，文字只在 title
    /class="ia-winbtns"/.test(hudSrc) &&
    /class="ia-winbtn"[\s\S]{0,80}?title="设置"[\s\S]{0,60}?@click="openSettings"/.test(hudSrc) &&
    /class="ia-winbtn"[\s\S]{0,80}?title="最小化到托盘（点托盘图标或 Ctrl\+Alt\+H 回来）"[\s\S]{0,60}?@click="hideToTray"/.test(hudSrc) &&
    /class="ia-winbtn danger" title="退出 HUD" @click="closeHud"/.test(hudSrc) &&
    !/ia-tbtn is-ico/.test(hudSrc) &&
    // 按钮正文里不再有「最小化 / 退出」这几个字（`>最小化<` / `>退出<` 都不许出现）
    !/>\s*最小化\s*</.test(hudSrc) &&
    !/>\s*退出\s*</.test(hudSrc) &&
    // 整组：满高、无缝、无边框；关那一枚悬停红底
    /\.ia-winbtns \{[^}]*align-self: stretch;/.test(hudSrc) &&
    /\.ia-winbtn \{[^}]*width: 40px;[\s\S]{0,120}?border: 0;/.test(hudSrc) &&
    /\.ia-winbtn\.danger:hover \{[^}]*background: #c42b1c;/.test(hudSrc),
);
check(
  "设置浮窗（ADR-0142）：设置 → 最小化 → 退出 一组；齿轮开合浮卡，不占 Tab",
  // 顺序：设置 → 最小化 → 退出（用户 2026-12-09 定的这一组顺序）
  (() => {
    const iSet = hudSrc.indexOf('title="设置"');
    const iMin = hudSrc.indexOf('title="最小化到托盘（点托盘图标或 Ctrl+Alt+H 回来）"');
    const iQuit = hudSrc.indexOf('title="退出 HUD"');
    return iSet > 0 && iSet < iMin && iMin < iQuit;
  })() &&
    // 浮窗：开合一个 ref，齿轮亮它；不再有 settings 这个 Tab / 页面
    /const settingsOpen = ref\(false\);/.test(hudSrc) &&
    /function openSettings\(\): void \{\s*\n\s*settingsOpen\.value = !settingsOpen\.value;/.test(hudSrc) &&
    /:class="\{ on: settingsOpen \}"/.test(hudSrc) &&
    !/infoTab === 'settings'/.test(hudSrc) &&
    !/class="hud-settings/.test(hudSrc) &&
    !/还没有可调的设置<\/b>\s*\n\s*<\/p>\s*\n\s*<\/section>/.test(hudSrc) &&
    // 浮卡本体：遮罩点外收起 + 卡头标题 / ✕；应用栏与 Tab 让出来（从栏下沿铺）
    /class="set-mask" @click\.self="settingsOpen = false"/.test(hudSrc) &&
    /class="set-card" role="dialog" aria-label="设置"/.test(hudSrc) &&
    /class="set-head"[\s\S]{0,120}?<b>设置<\/b>[\s\S]{0,200}?class="set-x" title="收起"/.test(hudSrc) &&
    /\.hud\.info \.set-mask \{\s*\n\s*inset: var\(--ia-bar-h\) 0 0;/.test(hudSrc) &&
    /ADR-0142/.test(read("docs/adr", "0142-appbar-icon-buttons-and-settings-page.md")),
);

// ── 设置页第一组：实况窗卡片（ADR-0143）──
{
  const sections = read("src", "hudSections.ts");
  const liveIds = [
    ...sections
      .slice(sections.indexOf("export const LIVE_CARDS"))
      .matchAll(/id: "([a-z]+)"/g),
  ].map((m) => m[1]);
  check(
    "实况窗卡片台账：六张按渲染顺序（ADR-0143 / 0176）",
    JSON.stringify(liveIds) ===
      JSON.stringify(["boss", "bonds", "rounds", "mobs", "output", "bounty"]) &&
      /export const LIVE_WIDTH_DEFAULT = 320;/.test(sections) &&
      /export const LIVE_WIDTH_MIN = 260;/.test(sections) &&
      /export const LIVE_WIDTH_MAX = 480;/.test(sections) &&
      // 卡片能逐张关掉：最小高度跟着收到 120，别在窗口底部留一块透明死区
      /pub const HUD_HEIGHT_MIN: f64 = 120.0;/.test(read("src-tauri", "src", "hud.rs")),
  );

  const cfgRs = read("src-tauri", "src", "config.rs");
  const types = read("src", "types.ts");
  check(
    "配置：liveWidth / liveCards 前后端同形，save_config 的 keep 保住它们（ADR-0143）",
    /pub live_width: Value,/.test(cfgRs) &&
      /pub live_cards: Value,/.test(cfgRs) &&
      /live_width: Value::Null,/.test(cfgRs) &&
      /live_cards: Value::Null,/.test(cfgRs) &&
      /cur\.live_width = keep\.7;/.test(read("src-tauri", "src", "lib.rs")) &&
      /cur\.live_cards = keep\.8;/.test(read("src-tauri", "src", "lib.rs")) &&
      /liveWidth\?: number \| null;/.test(types) &&
      /liveCards\?: Record<string, LiveCardPref> \| null;/.test(types) &&
      /liveWidth: null,/.test(read("src", "configStore.ts")) &&
      /liveCards: null,/.test(read("src", "configStore.ts")),
  );

  check(
    "写入口一条命令：save_live_layout 落盘 + 广播 live-layout + 重摆实况窗（ADR-0143）",
    /invoke<void>\("save_live_layout", \{ layout \}\)/.test(read("src", "api.ts")) &&
      /fn save_live_layout\(/.test(read("src-tauri", "src", "lib.rs")) &&
      /save_live_layout,/.test(read("src-tauri", "src", "lib.rs")) &&
      /app\.emit\("live-layout", layout\)/.test(read("src-tauri", "src", "lib.rs")) &&
      /hud::apply_live_width\(&app\)/.test(read("src-tauri", "src", "lib.rs")) &&
      /pub fn apply_live_width\(app: &tauri::AppHandle\)/.test(read("src-tauri", "src", "hud.rs")) &&
      /fn live_width\(app: &tauri::AppHandle\) -> f64/.test(read("src-tauri", "src", "hud.rs")) &&
      /let want_w = live_width\(app\);/.test(read("src-tauri", "src", "hud.rs")) &&
      /let live_w_px = \(live_width\(app\) \* scale\)\.round\(\)/.test(read("src-tauri", "src", "hud.rs")) &&
      /listen<\{ width: number \| null; cards: Record<string, \{ on\?: boolean; folded\?: boolean \}> \| null \}>\(\s*\n\s*"live-layout"/.test(
        read("src", "components", "HudApp.vue"),
      ),
  );

  check(
    "实况窗卡片：每块都有 liveCardOn 门控、默认折叠读 folded、设置组有宽度滑杆与七行开关（ADR-0143）",
    (hudSrc.match(/liveCardOn\('/g) ?? []).length >= 7 &&
      /function liveCardOn\(id: LiveCardId\): boolean/.test(hudSrc) &&
      /function liveCardFoldedDefault\(id: LiveCardId\): boolean/.test(hudSrc) &&
      /return picked === undefined \? liveCardFoldedDefault\(key\) : picked === true;/.test(hudSrc) &&
      /function toggleLiveCard\(id: LiveCardId\): void \{[\s\S]{0,160}?liveCardsOnCount\.value <= 1/.test(hudSrc) &&
      /class="set-group"/.test(hudSrc) &&
      /class="set-range"[\s\S]{0,400}?:min="LIVE_WIDTH_MIN"[\s\S]{0,200}?:max="LIVE_WIDTH_MAX"/.test(hudSrc) &&
      /v-for="c in LIVE_CARDS"/.test(hudSrc) &&
      /@change="toggleLiveCardFolded\(c\.id\)"/.test(hudSrc) &&
      /ADR-0143/.test(read("docs/adr", "0143-live-cards-width-visibility-fold.md")),
  );
}

// ── 设置页第二组：全局热键可重绑 + 页脚版本（ADR-0144）──
{
  const cfgRs = read("src-tauri", "src", "config.rs");
  const hudRs = read("src-tauri", "src", "hud.rs");
  const lib = read("src-tauri", "src", "lib.rs");
  const apiSrc2 = read("src", "api.ts");
  const types2 = read("src", "types.ts");
  check(
    "热键配置与命令：config.hotkeys 往返、save_config 的 keep、hud_set_hotkeys 注册（ADR-0144）",
    /pub hotkeys: Value,/.test(cfgRs) &&
      /hotkeys: Value::Null,/.test(cfgRs) &&
      /cur\.hotkeys = keep\.9;/.test(lib) &&
      /fn hud_set_hotkeys\(/.test(lib) &&
      /hud_set_hotkeys,/.test(lib) &&
      /hotkey_state,/.test(lib) &&
      /invoke<void>\("hud_set_hotkeys", \{ hotkeys \}\)/.test(apiSrc2) &&
      /invoke<\{ toggle: boolean; shot: boolean \}>\("hotkey_state"\)/.test(apiSrc2) &&
      /hotkeys\?: \{ toggle\?: HotkeySpec \| null; shot\?: HotkeySpec \| null \} \| null;/.test(types2) &&
      /hotkeys: null,/.test(read("src", "configStore.ts")),
  );

  check(
    "热键线程：改配置用线程消息重登记、只补失败那条、结果广播 hotkey-state（ADR-0144）",
    /const WM_HOTKEY_REREGISTER: u32 = 0x8000 \+ 1;/.test(hudRs) &&
      /static HOTKEY_PENDING: Mutex<Option<\(\(u32, u32\), \(u32, u32\)\)>> = Mutex::new\(None\);/.test(hudRs) &&
      /fn spec_of\(v: Option<&serde_json::Value>\) -> Option<\(u32, u32\)>/.test(hudRs) &&
      /pub fn rearm_hotkeys\(app: &tauri::AppHandle\)/.test(hudRs) &&
      /PostThreadMessageW\(tid, WM_HOTKEY_REREGISTER, 0, 0\);/.test(hudRs) &&
      /unsafe fn retry_missing\(app: &tauri::AppHandle\)/.test(hudRs) &&
      /SetTimer\(std::ptr::null_mut\(\), HOTKEY_RETRY_TIMER, 2000, None\);/.test(hudRs) &&
      /pub fn hotkey_flags\(\) -> \(bool, bool\)/.test(hudRs) &&
      /app\.emit\(\s*\n\s*"hotkey-state"/.test(hudRs),
  );

  check(
    "设置页热键组：键帽录制（至少一个修饰键 + 不许撞 + Esc 取消）+ 被占用标记（ADR-0144）",
    /const HOTKEY_DEFAULT: \{ toggle: HotkeySpec; shot: HotkeySpec \}/.test(hudSrc) &&
      /function vkOfKey\(e: KeyboardEvent\): number \| null/.test(hudSrc) &&
      /function onHotkeyKeydown\(e: KeyboardEvent\): void/.test(hudSrc) &&
      /if \(e\.key === "Escape"\) \{/.test(hudSrc) &&
      /if \(!ctrl && !alt && !shift && !win\) return;/.test(hudSrc) &&
      /if \(sameHotkey\(spec, other\)\) return;/.test(hudSrc) &&
      /document\.addEventListener\("keydown", onHotkeyKeydown, true\)/.test(hudSrc) &&
      /listen<\{ toggle: boolean; shot: boolean \}>\("hotkey-state"/.test(hudSrc) &&
      /hotkeyStatus && !hotkeyStatus\.toggle/.test(hudSrc) &&
      /class="set-key"/.test(hudSrc),
  );

  check(
    "设置页脚：应用版本 + 数据包版本，读 self_check / manifest（ADR-0144）",
    /class="set-foot"/.test(hudSrc) &&
      /版本 \{\{ appVersion \|\| "—" \}\}/.test(hudSrc) &&
      /数据包 \{\{ dataVersion \}\}/.test(hudSrc) &&
      /const appVersion = ref\(""\);/.test(hudSrc) &&
      /const dataVersion = ref\(""\);/.test(hudSrc) &&
      /\(await api\.selfCheck\(\)\)\.appVersion/.test(hudSrc) &&
      /manifest\.json/.test(hudSrc) &&
      /ADR-0144/.test(read("docs/adr", "0144-hotkeys-and-version-footer.md")),
  );

  check(
    "设置页棋子默认档位（ADR-0172）：按 box 初始化，走 player_chess_tiers + save_chess_bonus，不新开 Tab/窗口",
    /棋子默认档位[\s\S]{0,500}?@click="initChessBonusFromBox"/.test(hudSrc) &&
      /async function initChessBonusFromBox\(\): Promise<void>/.test(hudSrc) &&
      /await api\.playerChessTiers\(\)/.test(hudSrc) &&
      /await api\.saveChessBonus\(bonus\)/.test(hudSrc) &&
      /fn player_chess_tiers\(/.test(lib) &&
      /player_chess_tiers,/.test(lib) &&
      /invoke<Record<string, number>>\("player_chess_tiers"\)/.test(read("src", "api.ts")) &&
      /ADR-0172/.test(read("docs/adr", "0172-chess-bonus-from-player-box.md")),
  );
}

// ── 设置页：信息窗退出按钮默认要二次确认（ADR-0235）──
{
  const cfgRs = read("src-tauri", "src", "config.rs");
  const types = read("src", "types.ts");
  const store = read("src", "configStore.ts");
  const adr = read("docs/adr", "0235-info-window-exit-confirm.md");
  check(
    "配置：infoExitConfirm 前后端同形、缺省为 true = 二次确认（ADR-0235）",
    /pub info_exit_confirm: bool,/.test(cfgRs) &&
      /info_exit_confirm: true,/.test(cfgRs) &&
      /fn info_exit_confirm_defaults_to_true\(\)/.test(cfgRs) &&
      /infoExitConfirm\?: boolean;/.test(types) &&
      /infoExitConfirm: true,/.test(store) &&
      /ADR-0235/.test(adr),
  );
  check(
    "设置页「信息窗 · 退出按钮」两档（二次确认 / 直接退出），默认选二次确认（ADR-0235）",
    /<p class="set-group-h">信息窗<\/p>[\s\S]{0,1200}?class="set-seg"[\s\S]{0,1000}?二次确认[\s\S]{0,700}?直接退出/.test(
      hudSrc,
    ) &&
      /:class="\{ on: infoExitConfirm \}"/.test(hudSrc) &&
      /:class="\{ on: !infoExitConfirm \}"/.test(hudSrc) &&
      /@click="setInfoExitConfirm\(true\)"/.test(hudSrc) &&
      /@click="setInfoExitConfirm\(false\)"/.test(hudSrc) &&
      /const infoExitConfirm = computed\(\(\) => config\.infoExitConfirm !== false\);/.test(hudSrc) &&
      /function setInfoExitConfirm\(confirm: boolean\): void \{/.test(hudSrc) &&
      /void saveConfig\(\);/.test(hudSrc),
  );
  check(
    "信息窗 ✕：默认先弹确认卡（取消 / 退出；点卡外 / Esc 取消），确认后才调 close_hud（ADR-0235）",
    /function closeHud\(\): void \{\s*\n\s*if \(infoExitConfirm\.value\) \{\s*\n\s*exitConfirmOpen\.value = true;/.test(
      hudSrc,
    ) &&
      /function confirmExitHud\(\): void \{\s*\n\s*exitConfirmOpen\.value = false;\s*\n\s*void api\.closeHud\(\);/.test(
        hudSrc,
      ) &&
      /function cancelExitHud\(\): void \{\s*\n\s*exitConfirmOpen\.value = false;/.test(hudSrc) &&
      /v-if="exitConfirmOpen" class="exit-mask" @click\.self="cancelExitHud"/.test(hudSrc) &&
      /role="alertdialog" aria-modal="true" aria-label="退出确认"/.test(hudSrc) &&
      /<button class="exit-btn" autofocus @click="cancelExitHud">取消<\/button>/.test(hudSrc) &&
      /<button class="exit-btn danger" @click="confirmExitHud">确认退出<\/button>/.test(hudSrc) &&
      /if \(!exitConfirmOpen\.value \|\| e\.key !== "Escape"\) return;/.test(hudSrc) &&
      /watch\(exitConfirmOpen, \(open\) => \{\s*\n\s*if \(open\) hotkeyCapturing\.value = null;/.test(hudSrc) &&
      /\.exit-mask \{[\s\S]{0,200}?z-index: 50;/.test(hudSrc),
  );
}

// ── 实况窗外观：四级字体字号 / 文字透明度 + 卡片外观（ADR-0236）──
{
  const la = liveAppearanceKernel;
  const tiers = ["title", "main", "body", "aux"];
  const d = la.normalizeLiveAppearance(null);
  check(
    "实况窗外观默认值 = 现状：四级字号 / 文字 100%、文字颜色原配色，#0a0b0d 62%，薄底，盟约间隔 3px；没有信息密度（ADR-0236 / 0237 / 0238 / 0239）",
    JSON.stringify(la.LIVE_FONT_TIERS.map((t) => t.id)) === JSON.stringify(tiers) &&
      tiers.every(
        (t) => d.fontScale[t] === 1 && d.textOpacity[t] === 1 && d.textColor[t] === null,
      ) &&
      d.cardColor === "#0a0b0d" &&
      d.cardOpacity === 0.62 &&
      d.cardStyle === "filled" &&
      d.bondGap === 3 &&
      la.LIVE_BOND_GAP_MIN === 0 &&
      la.LIVE_BOND_GAP_MAX === 20 &&
      !("density" in d) &&
      !("LIVE_DENSITIES" in la) &&
      la.LIVE_FONT_SCALE_MIN === 0.8 &&
      la.LIVE_FONT_SCALE_MAX === 2,
  );
  const dirty = la.normalizeLiveAppearance({
    fontScale: { title: 5, main: 0.1, body: "x" },
    textOpacity: { aux: -1, body: 2 },
    textColor: { title: "#ABC", main: "not-a-color", aux: "#123456" },
    cardColor: "#ABC",
    cardOpacity: 99,
    cardStyle: "weird",
    bondGap: 99,
    density: "weird",
  });
  check(
    "实况窗外观归一化：缺省回落默认、字号夹到 0.8–2、透明度夹到 0–1、文字颜色合法 hex 保留 / 坏值回原配色",
    dirty.fontScale.title === 2 &&
      dirty.fontScale.main === 0.8 &&
      dirty.fontScale.body === 1 &&
      dirty.fontScale.aux === 1 &&
      dirty.textOpacity.aux === 0 &&
      dirty.textOpacity.body === 1 &&
      dirty.textOpacity.title === 1 &&
      dirty.textColor.title === "#aabbcc" &&
      dirty.textColor.main === null &&
      dirty.textColor.body === null &&
      dirty.textColor.aux === "#123456" &&
      dirty.cardColor === "#aabbcc" &&
      dirty.cardOpacity === 1 &&
      dirty.cardStyle === "filled" &&
      dirty.bondGap === 20 &&
      la.normalizeLiveAppearance({ bondGap: -5 }).bondGap === 0 &&
      !("density" in dirty),
  );
  const vars = la.liveAppearanceCssVars(
    la.normalizeLiveAppearance({
      fontScale: { title: 2, main: 0.8 },
      textOpacity: { title: 0.5 },
      textColor: { title: "#123456" },
      cardColor: "#123456",
      cardOpacity: 0.5,
      bondGap: 7,
    }),
  );
  check(
    "实况窗外观 CSS 变量：四级字号倍率 / 透明度百分比 / 文字颜色(null→currentColor) / rgba 底色 / 盟约间隔",
    vars["--lv-fs-title"] === "2" &&
      vars["--lv-fs-main"] === "0.8" &&
      vars["--lv-fs-body"] === "1" &&
      vars["--lv-fs-aux"] === "1" &&
      vars["--lv-op-title"] === "50%" &&
      vars["--lv-op-main"] === "100%" &&
      vars["--lv-fg-title"] === "#123456" &&
      vars["--lv-fg-main"] === "currentColor" &&
      vars["--lv-fg-body"] === "currentColor" &&
      vars["--lv-fg-aux"] === "currentColor" &&
      vars["--lv-card-bg"] === "rgba(18, 52, 86, 0.5)" &&
      vars["--lv-bond-gap"] === "7px",
  );
}

{
  const cfgRs = read("src-tauri", "src", "config.rs");
  const lib = read("src-tauri", "src", "lib.rs");
  const types = read("src", "types.ts");
  const store = read("src", "configStore.ts");
  const apiSrc = read("src", "api.ts");
  const hudSrc2 = read("src", "components", "HudApp.vue");
  const adr = read("docs/adr", "0236-live-appearance-settings.md");
  const adr2 = read("docs/adr", "0237-live-text-color-and-live-preview.md");
  const adr3 = read("docs/adr", "0238-live-bonds-six-columns-drop-density.md");
  const adr4 = read("docs/adr", "0239-live-bonds-flex-gap.md");
  const adr5 = read("docs/adr", "0240-settings-appearance-reset-to-heading.md");
  check(
    "实况窗外观配置与广播：liveAppearance / live_appearance、save_live_appearance、save_config keep（ADR-0236）",
    /pub live_appearance: Value,/.test(cfgRs) &&
      /live_appearance: Value::Null,/.test(cfgRs) &&
      /let keep_live_appearance = cur\.live_appearance\.clone\(\);/.test(lib) &&
      /cur\.live_appearance = keep_live_appearance;/.test(lib) &&
      /fn save_live_appearance\(/.test(lib) &&
      /cfg\.live_appearance = appearance\.clone\(\);/.test(lib) &&
      /app\.emit\("live-appearance", appearance\)/.test(lib) &&
      /save_live_appearance,/.test(lib) &&
      /liveAppearance\?: LiveAppearance \| null;/.test(types) &&
      /liveAppearance: null,/.test(store) &&
      /saveLiveAppearance: \(appearance: LiveAppearance\) =>\s*\n\s*invoke<void>\("save_live_appearance", \{ appearance \}\)/.test(
        apiSrc,
      ) &&
      /listen<LiveAppearance \| null>\("live-appearance"/.test(hudSrc2) &&
      /if \(IS_LIVE && !IS_OBS\) config\.liveAppearance = e\.payload \?\? null;/.test(
        hudSrc2,
      ) &&
      /ADR-0236/.test(adr),
  );
  check(
    "实况窗外观设置页：四级字体 × 字号 / 文字透明度（80–200 / 0–100）/ 文字颜色 + 卡片底色 / 不透明度 / 样式 / 恢复默认；没有信息密度",
    hudSrc2.indexOf('<p class="set-group-h">实况窗外观</p>') > 0 &&
      hudSrc2.indexOf('<p class="set-group-h">实况窗外观</p>') <
        hudSrc2.indexOf('<p class="set-group-h">实况窗卡片</p>') &&
      /v-for="t in liveFontRows"/.test(hudSrc2) &&
      /:min="LIVE_FONT_SCALE_MIN \* 100"/.test(hudSrc2) &&
      /:max="LIVE_FONT_SCALE_MAX \* 100"/.test(hudSrc2) &&
      /@input="setLiveFontScale\(t\.id, \$event\)"/.test(hudSrc2) &&
      /@input="setLiveTextOpacity\(t\.id, \$event\)"/.test(hudSrc2) &&
      /function setLiveFontScale\(tier: LiveFontTier, e: Event\): void/.test(hudSrc2) &&
      /function setLiveTextOpacity\(tier: LiveFontTier, e: Event\): void/.test(hudSrc2) &&
      /<span>颜色<\/span>/.test(hudSrc2) &&
      /const liveFontRows = computed\(\(\) =>/.test(hudSrc2) &&
      /v-if="t\.color"/.test(hudSrc2) &&
      /@input="setLiveTextColor\(t\.id, \$event\)"/.test(hudSrc2) &&
      /@click="setLiveTextColor\(t\.id, null\)"/.test(hudSrc2) &&
      /function setLiveTextColor\(tier: LiveFontTier, e: Event \| null\): void/.test(hudSrc2) &&
      /LIVE_FONT_COLOR_FALLBACK\[t\.id\]/.test(hudSrc2) &&
      /type="color"/.test(hudSrc2) &&
      /@input="setLiveCardColor"/.test(hudSrc2) &&
      /@change="setLiveCardColor"/.test(hudSrc2) &&
      /@input="setLiveCardOpacity"/.test(hudSrc2) &&
      /<span class="set-k">盟约间隔<\/span>/.test(hudSrc2) &&
      /:min="LIVE_BOND_GAP_MIN"/.test(hudSrc2) &&
      /:max="LIVE_BOND_GAP_MAX"/.test(hudSrc2) &&
      /@input="setLiveBondGap"/.test(hudSrc2) &&
      /function setLiveBondGap\(e: Event\): void/.test(hudSrc2) &&
      /@input="setLiveWidth"/.test(hudSrc2) &&
      /v-for="s in LIVE_CARD_STYLES"/.test(hudSrc2) &&
      /@click="setLiveCardStyle\(s\.id\)"/.test(hudSrc2) &&
      !/信息密度/.test(hudSrc2) &&
      !/LIVE_DENSITIES/.test(hudSrc2) &&
      !/setLiveDensity/.test(hudSrc2) &&
      /:disabled="!liveLookUsesCardFill"/.test(hudSrc2) &&
      /@click="resetLiveAppearance"/.test(hudSrc2) &&
      /function resetLiveAppearance\(\): void/.test(hudSrc2) &&
      /ADR-0237/.test(adr2) &&
      /ADR-0238/.test(adr3) &&
      /ADR-0239/.test(adr4),
  );
  check(
    "设置页：「恢复默认」按钮移到「实况窗外观」组头右侧，说明文本和组尾那一行都删掉（ADR-0240）",
    /class="set-group-head">\s*<p class="set-group-h">实况窗外观<\/p>\s*<button class="set-reset"[^>]*@click="resetLiveAppearance">\s*恢复默认\s*<\/button>\s*<\/div>/.test(
      hudSrc2,
    ) &&
      (hudSrc2.match(/class="set-reset"/g) ?? []).length === 1 &&
      !/默认值 = 当前实况窗外观/.test(hudSrc2) &&
      !/set-appearance-foot/.test(hudSrc2) &&
      !/set-hint/.test(hudSrc2) &&
      /\.set-group-head \{[\s\S]{0,180}?display: flex;[\s\S]{0,180}?align-items: center;[\s\S]{0,180}?justify-content: space-between;/.test(
        hudSrc2,
      ) &&
      /\.set-group-head \.set-group-h \{[\s\S]{0,80}?margin: 0;/.test(hudSrc2) &&
      /ADR-0240/.test(adr5),
  );
  check(
    "实况窗外观只挂桌面实况窗：liveLookActive = IS_LIVE && !IS_OBS，根节点 style + data-lv-style；颜色变量走 --lv-fg-*（ADR-0236 / 0237）",
    /const liveLook = computed\(\(\) => normalizeLiveAppearance\(config\.liveAppearance\)\);/.test(hudSrc2) &&
      /const liveLookActive = IS_LIVE && !IS_OBS;/.test(hudSrc2) &&
      /:style="liveLookStyle"\s*\n\s*v-bind="liveLookAttrs"/.test(hudSrc2) &&
      /function patchLiveAppearance\(next: LiveAppearance\): Promise<void>/.test(hudSrc2) &&
      /let liveAppearancePending: LiveAppearance \| null = null;/.test(hudSrc2) &&
      /let liveAppearanceSaving = false;/.test(hudSrc2) &&
      /while \(liveAppearancePending\) \{/.test(hudSrc2) &&
      /const sending = liveAppearancePending;/.test(hudSrc2) &&
      /await api\.saveLiveAppearance\(sending\);/.test(hudSrc2) &&
      /await new Promise<void>\(\(resolve\) => window\.setTimeout\(resolve, 16\)\);/.test(
        hudSrc2,
      ) &&
      /let liveLayoutPending: \{/.test(hudSrc2) &&
      /liveLayoutPending = \{ width, cards \};/.test(hudSrc2) &&
      /await api\.saveLiveLayout\(sending\);/.test(hudSrc2) &&
      /liveAppearanceCssVars\(liveLook\.value\)/.test(hudSrc2) &&
      /-webkit-text-fill-color: color-mix\(in srgb, var\(--lv-fg-title, currentColor\) var\(--lv-op-title\), transparent\)/.test(
        hudSrc2,
      ) &&
      /-webkit-text-fill-color: color-mix\(in srgb, var\(--lv-fg-aux, currentColor\) var\(--lv-op-aux\), transparent\)/.test(
        hudSrc2,
      ) &&
      /colorStyle: \{ background: pickColor \}/.test(hudSrc2) &&
      !/\.set-font-pick\.original/.test(hudSrc2) &&
      /font-size: calc\(9px \* var\(--lv-fs-title\)\);/.test(hudSrc2) &&
      /\.hud\.live\[data-lv-style="filled"\] \.st-block/.test(hudSrc2) &&
      /\.hud\.live\[data-lv-style="outline"\] \.st-card/.test(hudSrc2) &&
      /\.hud\.live\[data-lv-style="bare"\] \.st-card/.test(hudSrc2) &&
      !/data-lv-density/.test(hudSrc2) &&
      /background: var\(--lv-card-bg\);/.test(hudSrc2),
  );
  check(
    "盟约网格：固定格宽 32px×aux 倍率、固定可调间隔（--lv-bond-gap）、flex-wrap 能放几个放几个；旧的六列公式已删（ADR-0239）",
    /\.hud\.live\[data-lv-style\] \.bond-items \{[\s\S]{0,300}?display: flex;[\s\S]{0,120}?flex-wrap: wrap;[\s\S]{0,160}?gap: var\(--lv-bond-gap, 3px\);/.test(
      hudSrc2,
    ) &&
      /\.hud\.live\[data-lv-style\] \.bond \{[\s\S]{0,160}?flex: 0 0 calc\(32px \* var\(--lv-fs-aux, 1\)\);/.test(
        hudSrc2,
      ) &&
      !/16\.6667% - 2\.5px/.test(hudSrc2) &&
      /\.obs-live \.bond-items \{[\s\S]{0,140}?grid-template-columns: repeat\(6, minmax\(0, 1fr\)\);/.test(
        read("src", "obs", "obs.css"),
      ),
  );
}

// ── 记录页首领回合的输出只留自己的干员（ADR-0145）──
{
  const adr = read("docs/adr", "0145-record-output-own-operators-only.md");
  check(
    "记录页 R14/R15 输出只留自己的干员：队友那几行整行丢、分母跟着重算；实况卡也不再画联防行（ADR-0145 / 0216）",
    // 行过滤与占比口径已搬进 hudOutput.ts，由「输出投影·记录页：只留自己布阵里的干员…」
    // 的 fixture 行为断言守着；这里只留模板与文档不变量。
    // 记录页和实况卡都不再出现「联防」标记
    !/rec-bd-ally/.test(hudSrc) &&
      !/bd-ally/.test(hudSrc) &&
      // 口径与来历
      /只留自己的干员/.test(adr) &&
      /认不出自己的布阵/.test(adr) &&
      /占我自己总输出/.test(adr),
  );
}

// ── 输出行悬停加「单次最高」（ADR-0146）──
{
  const adr = read("docs/adr", "0146-max-single-hit-in-hover.md");
  const live = read("src", "liveRounds.ts");
  // `mem` 这份文件后面才声明（ADR-0123 那一节），这里单独读一份，别踩 TDZ
  const memRs = read("src-tauri", "src", "memrounds.rs");
  check(
    "单次最高：读 `outputDamageRange` 两端取绝对值取大，只进悬停并落盘（ADR-0146）",
    // Rust：`+0x10` / `+0x14` 两端都读，各自 abs 后取大；不合理读数当没读到
    /fn peak_of\(h: w::Handle, val: usize\) -> f64/.test(memRs) &&
      /rd_f32\(h, val \+ 0x10\)/.test(memRs) &&
      /rd_f32\(h, val \+ 0x14\)/.test(memRs) &&
      /let peak = peak_of\(h, val as usize\);/.test(memRs) &&
      /max_hit: peak,/.test(memRs) &&
      // 记录：落盘字段 + 老存档同形（0 不写进 JSON）
      /#\[serde\(default, skip_serializing_if = "is_zero_f64"\)\]/.test(memRs) &&
      /fn is_zero_f64\(v: &f64\) -> bool/.test(memRs) &&
      /std::collections::BTreeMap<String, \(f64, Vec<f32>, f64, f64\)>/.test(memRs) &&
      /if r\.max_hit > e\.2 \{/.test(memRs) &&
      /单次最高各自取最大/.test(memRs) &&
      // 前端：两份类型都带 maxHit；悬停里的「单次最高」由 hudOutput.ts 的行为断言守着
      // （「…悬停带分桶 / 单次最高 / 召唤物」「…单次最高不跟着混进来」）
      /maxHit\?: number;/.test(live) &&
      /只进.*悬停/.test(adr) &&
      /治疗/.test(adr),
  );
}
// ── 首领榜单按「这场战斗」记账（ADR-0147）──
{
  const adr = read("docs/adr", "0147-boss-board-per-battle.md");
  const memRs = read("src-tauri", "src", "memrounds.rs");
  check(
    "首领榜单换战斗整份顶掉：`bossHp` 当战斗身份，冒充的那份先清空（ADR-0147）",
    /boss_damage_hp: std::collections::BTreeMap<i32, i32>/.test(memRs) &&
      /let new_battle = boss_hp > 0/.test(memRs) &&
      /\.map\(\|h\| boss_hp > \*h\)/.test(memRs) &&
      /stale_after_new_battle = true;/.test(memRs) &&
      /if stale_after_new_battle \{\s*\n\s*self\.boss_damage\.remove\(&round\);/.test(memRs) &&
      // 单测：R15 的鸿雪要能顶掉 R14 的收尾
      /换战斗的榜单顶掉上一场的冒充/.test(memRs) &&
      // 口径文档
      /鸿雪/.test(adr) &&
      /换一场就变|换战斗/.test(adr) &&
      /对领袖伤害/.test(adr),
  );
}

// ── 状态候选：和链上阶段头对得上的那批不设上限（ADR-0148）──
{
  const adr = read("docs/adr", "0148-status-candidates-chain-first.md");
  const memRs = read("src-tauri", "src", "memrounds.rs");
  check(
    "状态候选分两批：链上对得上的单独收、不设上限，选型先取它（ADR-0148）",
    /status_chain: Vec<\(usize, u64\)>/.test(memRs) &&
      /fn status_chain_match\(buf: &\[u8\], p: usize, head: \(i32, i32, i64\)\) -> bool/.test(memRs) &&
      /let chain_ok = chain\.is_some_and\(\|h\| status_chain_match\(&buf, p, h\)\);/.test(memRs) &&
      // 链上那批不设上限（4096 是防御性上限），老口径的上限留着当兜底
      /StatusBucket::Chain => out\.status_chain\.push\(\(va, v\)\)/.test(memRs) &&
      // 选型顺序 + 类名宽免
      /let \(b, n\) = pick_status\(&probes\.status_chain, false\)/.test(memRs) &&
      /let \(b, n\) = pick_status\(&probes\.status, true\)/.test(memRs) &&
      /if require_name \|\| name\.is_some\(\)/.test(memRs) &&
      // 日志多一列 链=
      /状态=\{\} 链=\{\} 类=\{\} 协议=\{\} 状态名=\{\}/.test(memRs) &&
      /status_chain: probes\.status_chain\.len\(\)/.test(memRs) &&
      // 单测与口径
      /链上阶段头决定要不要单独收/.test(memRs) &&
      /不设上限/.test(adr) &&
      /链上/.test(adr),
  );
}

// ── 状态候选：类指针就是本进程状态类的那批不设上限（ADR-0149）──
{
  const adr = read("docs/adr", "0149-status-candidates-by-class-ptr.md");
  const memRs = read("src-tauri", "src", "memrounds.rs");
  check(
    "状态候选按类指针优先：命中的单独收、不设上限，选型先取它（ADR-0149）",
    /static STATUS_CLASS: std::sync::atomic::AtomicU64/.test(memRs) &&
      /status_exact: Vec<\(usize, u64\)>/.test(memRs) &&
      /fn status_bucket\(/.test(memRs) &&
      /StatusBucket::Exact => out\.status_exact\.push\(\(va, v\)\)/.test(memRs) &&
      // 选型先取类指针那批，且不强制类名
      /pick_status\(&probes\.status_exact, false\)/.test(memRs) &&
      // 日志多一列 类=
      /状态=\{\} 链=\{\} 类=\{\} 协议=\{\} 状态名=\{\}/.test(memRs) &&
      /status_exact: probes\.status_exact\.len\(\)/.test(memRs) &&
      // 按名字引导 + 学习（名字串在映射区、类结构在私有堆：必须拆开扫；ADR-0152 起一次认三个）
      /class_from_names_split\(handle, &module, all, &NAMES\)/.test(memRs) &&
      /STATUS_CLASS\.store\(cls, Ordering::SeqCst\)/.test(memRs) &&
      // 单测与口径
      /状态候选按类指针优先分桶/.test(memRs) &&
      /身份/.test(adr) &&
      /不设.*上限/.test(adr),
  );
}

// ── 没扫到服务端状态时提示档不算命中，必须退到全量（ADR-0150）──
{
  const adr = read("docs/adr", "0150-want-status-escalates-to-full.md");
  const memRs = read("src-tauri", "src", "memrounds.rs");
  check(
    "没扫到服务端状态时提示档不算命中，必须退到全量（ADR-0150）",
    /fn hint_enough\(/.test(memRs) &&
      /want_status: bool,/.test(memRs) &&
      /need_full = true;/.test(memRs) &&
      /allow_full \|\| saw_stale_status \|\| need_full/.test(memRs) &&
      // worker 把「没扫到服务端状态」这条重扫的原因传进去
      /no_status_scan,\s*\n\s*&mut stat,/.test(memRs) &&
      // 单测与口径
      /没扫到状态时提示档不算命中/.test(memRs) &&
      /提示档不算命中/.test(adr),
  );
}

check(
  "实况窗没有标题栏：四段头 / 战场搬进转储，盟约未读到时只留一句（ADR-0093）",
  // 标题栏整条删除，顶上那条 8px 透明拖动带后来也删了（ADR-0098：改成首卡块头）
  !/class="hud-head"/.test(hudSrc) &&
    !/class="hud-title"/.test(hudSrc) &&
    !/^\.hud-head/m.test(hudSrc) &&
    !/hud-drag/.test(hudSrc) &&
    // 难度 / 回合 / 阶段 / 倒计时那一行与战场行都不在看板上
    !/class="st-head"/.test(hudSrc) &&
    !/class="st-field"/.test(hudSrc) &&
    !/^\.st-head/m.test(hudSrc) &&
    !/^\.st-field/m.test(hudSrc) &&
    // 但转储里要写出这一行（「看板头」）
    /看板头 \$\{input\.head\}/.test(read("src", "hudDebug.ts")) &&
    /head: \[statusHead\.value\.mode/.test(hudSrc) &&
    /label: battlefieldLabel\.value/.test(hudSrc) &&
    // 禁用盟约没读到：只留那行提示，图标行整块不画（读到才铺）
    /v-if="!bondsReady"[\s\S]{0,160}?本局禁用盟约还没读到/.test(hudSrc) &&
    /<template v-else>[\s\S]{0,120}?<div v-for="g in bondRows"/.test(hudSrc) &&
    !/dim: !bondsReady/.test(hudSrc),
);
check(
  "实况窗整窗透明（ADR-0094）：CSS 无底板 / 无描边 / 无角标，信息窗仍是不透明面板",
  /\.hud\.live \{[^}]*background: transparent;/.test(hudSrc) &&
    /\.hud\.live \{[^}]*border: 0;/.test(hudSrc) &&
    /\.hud\.live::after \{[^}]*display: none;/.test(hudSrc) &&
    // 信息窗那层还在（它是普通窗口，不是贴在游戏上的看板）
    /\.hud\.info \{[\s\S]{0,900}?background: var\(--ia-bg\);/.test(hudSrc),
);
check(
  "实况窗信息块：薄卡 + 统一块头 + 四维 2×2 + 首领也有四维（ADR-0095）",
  /class="st-block"/.test(hudSrc) &&
    /\.st-block \{[\s\S]{0,200}?background: rgba\(10, 11, 13, 0\.62\)/.test(hudSrc) &&
    /\.st-cards \{[\s\S]{0,160}?grid-template-columns: 1fr 1fr/.test(hudSrc) &&
    // 2026-12-11 起所有出怪卡同尺寸：不再有 `.st-card.big`（特训 / 首领也两列，ADR-0169）
    !/\.st-card\.big/.test(hudSrc) &&
    /v-for="s in statCellsOf\(runBossEnemyId\)"/.test(hudSrc) &&
    /\.st-boss-stats \{/.test(hudSrc) &&
    /\.bond-disc \{[\s\S]{0,400}?width: 26px/.test(hudSrc) &&
    /\.bond-items \{[\s\S]{0,160}?repeat\(auto-fill, minmax\(32px, 1fr\)\)/.test(hudSrc),
);
// 用户 2026-12-11：「实况窗的出怪卡，特训敌人不要一种占一行了，统一一行两张。」（ADR-0169）
{
  const adr = read("docs/adr", "0169-enemy-cards-two-columns.md");
  check(
    "出怪卡模板：一律两列、不再有大卡、四维统一 2×2（ADR-0169；卡字段行为见出怪卡断言）",
    /\.st-cards \{[\s\S]{0,200}?grid-template-columns: 1fr 1fr/.test(hudSrc) &&
      !/\.st-card\.big/.test(hudSrc) &&
      !/:class="\{ big: c\.big \}"/.test(hudSrc) &&
      /\.st-stats \{[\s\S]{0,160}?grid-template-columns: 1fr 1fr/.test(hudSrc) &&
      adr.includes("ADR-0169") &&
      adr.includes("两列"),
  );
}
// 用户 2026-12-11：「出怪卡的战斗力去了。改成显示该怪的攻击性，如果是远程则显示其攻击半径，
// 类似这样『远程(1.7) 法术』。」（ADR-0170）
{
  const adr = read("docs/adr", "0170-enemy-card-attack-style.md");
  const kit = read("packages", "sph-kit", "src", "enemyModel.ts");
  const dex = dataJson("data", "enemies.json");
  let kernel = null;
  try {
    kernel = await import(new URL("../packages/sph-kit/src/enemyModel.ts", import.meta.url).href);
  } catch {
    console.log("  （跳过 ADR-0170 的行为断言：当前 Node 不能直接 import .ts）");
  }
  const style = (id) => {
    const e = dex.enemies?.[id];
    return e ? kernel.attackStyleOf(e, kernel.baseLevel(e)) : "";
  };
  check(
    "出怪卡第二行：类别 · 攻击性（远程带半径），战力不再上屏（ADR-0170）",
    /export function attackStyleOf\(/.test(kit) &&
      /function attackKindParts\(/.test(kit) &&
      kit.includes('withRadius && level.applyWay === "RANGED" && level.rangeRadius > 0') &&
      /attackKindParts\(enemy, level, false\)/.test(kit) &&
      hudSrc.includes('attackStyleOf, baseLevel') &&
      /function attackStyleTextOf\(enemyId: string\): string/.test(hudSrc) &&
      /\{\{ attackStyleTextOf\(c\.id\) \}\}/.test(hudSrc) &&
      !/战力 \{\{ fmtPower/.test(hudSrc) &&
      !/function fmtPower\(/.test(hudSrc) &&
      (!kernel ||
        !dex ||
        (style("enemy_1011_wizard") === "远程(1.8) 法术" &&
          style("enemy_1000_gopro") === "近战 物理" &&
          style("enemy_1008_ghost") === "不攻击 无伤害" &&
          style("enemy_1085_sotiwz") === "远程 法术" &&
          style("enemy_1113_empace") === "近战&远程 物理" &&
          kernel.attackKindOf(dex.enemies.enemy_1011_wizard, kernel.baseLevel(dex.enemies.enemy_1011_wizard)) ===
            "远程 法术")) &&
      adr.includes("ADR-0170") &&
      adr.includes("远程"),
  );
}
check(
  "实况窗块顺序与折叠：首领第一、盟约第二，每块块头可折叠（ADR-0097）",
  (() => {
    const iBoss = hudSrc.indexOf('class="hud-boss ia-section"');
    const iBonds = hudSrc.indexOf('class="hud-bonds ia-section"');
    const iStatus = hudSrc.indexOf('class="hud-status ia-section"');
    return iBoss > 0 && iBoss < iBonds && iBonds < iStatus;
  })() &&
    ["boss", "bonds", "rounds", "mobs", "bounty"].every((k) =>
      new RegExp(`toggleLiveBlock\\('${k}'\\)`).test(hudSrc),
    ) &&
    /const liveShut = ref<Record<string, boolean>>\(\{\}\)/.test(hudSrc) &&
    /\.st-bh\.shut \.st-chev \{[\s\S]{0,80}?rotate\(-90deg\)/.test(hudSrc) &&
    /\.st-bh \{[\s\S]{0,260}?cursor: pointer;/.test(hudSrc),
);
// 用户 2026-12-11：「实况窗的盟约卡，标题栏添加一个『可用/禁用』切换按钮，可用状态显示可用盟约，
// 禁用状态显示禁用盟约。」两半由同一份禁用集算出来（互补），切到哪一半就铺哪一半（ADR-0168）。
{
  const adr = read("docs/adr", "0168-live-bonds-banned-switch.md");
  const model = read("src", "hudModel.ts");
  check(
    "实况窗盟约卡：块头「可用 / 禁用」两档，两半互补、禁用用不可用盘（ADR-0168）",
    /const liveBans = computed/.test(hudSrc) &&
      /const bondShow = ref<"usable" \| "banned">\("usable"\)/.test(hudSrc) &&
      /const bondRows = computed\(\(\) => \(bondShow\.value === "usable"/.test(hudSrc) &&
      /usableBonds\(bonds\.value, liveBans\.value\)/.test(hudSrc) &&
      /bannedBonds\(bonds\.value, liveBans\.value\)/.test(hudSrc) &&
      /usableCount/.test(hudSrc) &&
      /bannedCount/.test(hudSrc) &&
      /class="st-seg"/.test(hudSrc) &&
      /@click\.stop="bondShow = 'usable'"/.test(hudSrc) &&
      /@click\.stop="bondShow = 'banned'"/.test(hudSrc) &&
      /v-for="g in bondRows"/.test(hudSrc) &&
      /:class="\{ banned: bondShow === 'banned' \}"/.test(hudSrc) &&
      /全部可用/.test(hudSrc) &&
      // 两半同一套分组壳：一个 filter 取可用、一个取禁用，分组不会分叉
      /function bondGroupShell\(/.test(model) &&
      /return bondGroupShell\(bonds\.filter\(\(b\) => !bannedSet\.has\(b\.bondId\)\)\)/.test(model) &&
      /return bondGroupShell\(bonds\.filter\(\(b\) => bannedSet\.has\(b\.bondId\)\)\)/.test(model) &&
      // 两档描金（与「总伤害 / DPS」同一套色），禁用盘与研究里的不可用盘同源
      /\.st-seg-btn\.on \{[\s\S]{0,160}?color: #d8b071;/.test(hudSrc) &&
      /\.hud-bonds \.bond\.banned \{[\s\S]{0,120}?color: var\(--ak-dim-2\);/.test(hudSrc) &&
      /\.hud-bonds \.bond\.banned \.bond-disc \{[\s\S]{0,320}?--disc-fill: #2c403b;/.test(hudSrc) &&
      adr.includes("ADR-0168"),
  );
}
check(
  "拖动柄就是首卡块头：整条可拖，折叠让给右侧那枚按钮（ADR-0098 / ADR-0100）",
  /class="st-bh is-drag"[\s\S]{0,160}?@pointerdown="dragLive"/.test(hudSrc) &&
    /\.st-bh\.is-drag \{[\s\S]{0,160}?cursor: move;/.test(hudSrc) &&
    // 拖动柄不能是 `<button>`：整条要能按下去拖
    !/<button[^>]*class="st-bh is-drag"/.test(hudSrc) &&
    // 折叠走自己那枚按钮
    /class="st-fold"[\s\S]{0,200}?toggleLiveBlock\('boss'\)/.test(hudSrc) &&
    /\.st-fold \{[\s\S]{0,200}?width: 16px;/.test(hudSrc) &&
    // 加载中 / 加载失败那一屏还没有卡片：那一行文字兼任拖动柄
    /class="hud-error" @pointerdown="dragLive"/.test(hudSrc) &&
    /class="hud-loading" @pointerdown="dragLive"/.test(hudSrc),
);
check(
  "拖动不依赖窗口激活：Rust 自绘 SetWindowPos + SWP_NOACTIVATE（ADR-0100）",
  // 页面里不再有原生拖动属性：那套走 `WM_NCLBUTTONDOWN`，要求窗口拿到激活；游戏全屏时拖不动
  !/data-tauri-drag-region/.test(hudSrc) &&
    /@pointerdown="dragInfo"/.test(hudSrc) &&
    /fn begin_drag/.test(hudRs) &&
    /SetWindowPos/.test(hudRs) &&
    /SWP_NOACTIVATE/.test(hudRs) &&
    /fn end_drag/.test(hudRs) &&
    /setPointerCapture/.test(hudSrc) &&
    /hud::hud_drag_end,/.test(read("src-tauri", "src", "lib.rs")) &&
    /dragEnd: \(\) => invoke<void>\("hud_drag_end"\)/.test(read("src", "api.ts")) &&
    /hud::hud_drag,/.test(read("src-tauri", "src", "lib.rs")) &&
    /invoke<void>\("hud_drag", \{ label \}\)/.test(read("src", "api.ts")) &&
    // 按钮 / 输入框上按下不拖（否则点 hud / 最小化会把窗口带着走）
    /closest\("button, a, input, select, textarea"\)/.test(hudSrc),
);
check(
  "托盘 + 两窗各自显隐：实况窗 = 意图 && 游戏前台，Ctrl+Alt+H 只管信息窗（ADR-0099）",
  (() => {
    const trayRs = read("src-tauri", "src", "tray.rs");
    const winRs = read("src-tauri", "src", "win.rs");
    const libSrc = read("src-tauri", "src", "lib.rs");
    const apiSrc = read("src", "api.ts");
    return (
      // ① 托盘：tray-icon feature、勾选菜单、左键切信息窗、图标复用应用图标
      /tauri = \{ version = "2", features = \["tray-icon"\] \}/.test(read("src-tauri", "Cargo.toml")) &&
      /CheckMenuItem::with_id/.test(trayRs) &&
      /show_menu_on_left_click\(false\)/.test(trayRs) &&
      /MouseButton::Left/.test(trayRs) &&
      /default_window_icon\(\)/.test(trayRs) &&
      /MENU_HUD/.test(trayRs) &&
      // ② 状态模型：意图 && 该不该显示；两窗拆成各自的函数，旧的「两窗一起」不许回来
      /static LIVE_WANTED: AtomicBool/.test(hudRs) &&
      /static GAME_RUNNING: AtomicBool/.test(hudRs) &&
      /static GAME_FOREGROUND: AtomicBool/.test(hudRs) &&
      /static SELF_FOREGROUND: AtomicBool/.test(hudRs) &&
      /let want = live_wanted\(\) && live_allowed\(\);/.test(hudRs) &&
      // 「本 HUD 在前台」只在**从游戏点过来**时才算还在玩（游戏在后台点信息窗不能叫出看板）
      /static SELF_FROM_GAME: AtomicBool/.test(hudRs) &&
      /game_foreground\(\) \|\| \(self_foreground\(\) && self_from_game\(\)\)/.test(hudRs) &&
      /fn note_latch/.test(hudRs) &&
      // 藏要等一个去抖窗口（托盘菜单 / 任务切换器会让前台闪一下）
      /const HIDE_AFTER_MS: u64 = \d+;/.test(hudRs) &&
      /fn start_foreground_watch/.test(hudRs) &&
      /fn show_info/.test(hudRs) &&
      /fn hide_info/.test(hudRs) &&
      /fn show_live/.test(hudRs) &&
      /fn hide_live/.test(hudRs) &&
      !/fn show_hud|fn hide_hud/.test(hudRs) &&
      // ③ 前台判据：前台窗口的 pid 属于哪个进程（ToolHelp 认进程名，不碰内存、
      //    也不要求能 OpenProcess 提权进程）；自己 / 游戏 / 别人三态
      /fn foreground_kind/.test(winRs) &&
      /fn game_running/.test(winRs) &&
      /ForegroundKind::SelfApp/.test(winRs) &&
      /CreateToolhelp32Snapshot/.test(winRs) &&
      /PROCESSENTRY32W/.test(winRs) &&
      /Arknights\.exe/.test(winRs) &&
      // ④ 热键只切信息窗
      /if msg\.wParam as i32 == HOTKEY_TOGGLE_ID \{[\s\S]{0,60}?toggle_hud\(app\);/.test(hudRs) &&
      /fn toggle_hud[\s\S]{0,120}?toggle_info\(app\);/.test(hudRs) &&
      // ⑤ 两条新命令：Rust 注册 + 前端 api.ts + 应用栏两枚按钮（名字就是 hud / 最小化）
      /hud::hud_set_live,/.test(libSrc) &&
      /hud::hud_hide_info,/.test(libSrc) &&
      /invoke<HudState>\("hud_set_live", \{ visible \}\)/.test(apiSrc) &&
      /invoke<HudState>\("hud_hide_info"\)/.test(apiSrc) &&
      /@click="toggleLiveWanted"[\s\S]{0,140}?hud/.test(hudSrc) &&
      // 「最小化」那枚是图标按钮（ADR-0142），名字只留在 title 里
      /title="最小化到托盘（点托盘图标或 Ctrl\+Alt\+H 回来）"[\s\S]{0,40}?@click="hideToTray"/.test(hudSrc) &&
      // ⑥ 状态广播 + 前端整份替换
      /app\.emit\("hud-state", hud_state_of\(app\)\)/.test(hudRs) &&
      /listen<HudState>\("hud-state"/.test(hudSrc)
    );
  })(),
);

check(
  "隐藏首领第 15 回合才露出来（看板那枚卡 + 图鉴的「本局」标记，ADR-0093）",
  /const hiddenBossRevealed = computed\(\(\) => run\.value\.round >= 15\)/.test(hudSrc) &&
    /v-if="hiddenBossRevealed"/.test(hudSrc) &&
    /hiddenBossRevealed\.value \? hiddenBossId\.value : null/.test(hudSrc),
);
check(
  "图鉴页不显示「精锐 / 初始」（那是详情页的态切换，ADR-0092 §3）",
  !/class="ia-row-meta">[^<]*(精锐|初始)/.test(hudSrc) &&
    !/class="ri-meta">[\s\S]{0,200}?(精锐|初始)/.test(read("src", "components", "ChessDex.vue")),
);
check(
  "详情页在信息窗里是「一页」：应用栏露着、压过 Tab、敌人与棋子同一套（ADR-0092 §9）",
  // 两个详情都从应用栏下沿开始，且不盖住应用栏
  /--ia-bar-h: 44px;/.test(hudSrc) &&
    /height: var\(--ia-bar-h\);/.test(hudSrc) &&
    /\.hud\.info \.detail-mask \{[\s\S]{0,200}?inset: var\(--ia-bar-h\) 0 0;/.test(hudSrc) &&
    /\.hud\.info \.detail-mask \{[\s\S]{0,260}?z-index: 45;/.test(hudSrc) &&
    /\.hud\.info \.chess-dex :deep\(\.cd-mask\.sheet\) \{[\s\S]{0,120}?top: var\(--ia-bar-h\);/.test(hudSrc) &&
    // 头部同一套：44 头像 + 11px 副标题 + 写着回哪一页的按钮
    /\.hud\.info \.detail-avatar \{[\s\S]{0,80}?width: 44px;/.test(hudSrc) &&
    /\.hud\.info \.detail-sub \{[\s\S]{0,60}?font-size: 11px;/.test(hudSrc) &&
    /\.cd-mask\.sheet \.cd-sub \{[\s\S]{0,60}?font-size: 11px;/.test(read("src", "components", "ChessDex.vue")) &&
    /IS_LIVE \? "✕" : "‹ 敌人图鉴"/.test(hudSrc) &&
    /"‹ 棋子图鉴"/.test(read("src", "components", "ChessDex.vue")) &&
    // 实况窗那张卡不变：仍是盖住整窗的遮罩
    /\.detail-mask \{[^}]*inset: 0;/.test(hudSrc),
);
check(
  "点击穿透整套删了（ADR-0094）：Rust 不再 ignore 鼠标、前端没有开关、命令也注销",
  !/ignore_cursor_events/.test(hudRs) &&
    !/CLICK_THROUGH/.test(hudRs) &&
    !/set_click_through|hud_set_click_through/.test(hudRs) &&
    !/HOTKEY_LOCK/.test(hudRs) &&
    !/setHudClickThrough|hud_set_click_through/.test(read("src", "api.ts")) &&
    !/clickThrough|toggleClickThrough|hud-click-through/.test(hudSrc) &&
    // 路线覆盖层那个窗口仍然是穿透的：它盖在游戏上、不该吃鼠标
    /set_ignore_cursor_events\(true\)/.test(read("src-tauri", "src", "overlay.rs")),
);
// 棋子图鉴（ADR-0089）：加一个组件要同时落地「台账 / 分组 / 入口 / 数据 / 纯内核」。
const chessSrc = read("src", "components", "ChessDex.vue");
const chessKernel = read("src", "chessDex.ts");
check(
  "棋子图鉴：台账 / 信息窗 / 入口 / 内核 / 数据都在（ADR-0089 + ADR-0091）",
  /id: "chess"[\s\S]{0,240}?group: "info"/.test(sectionsSrc) &&
    /"hud-info": \(\) => import\("\.\/components\/HudApp\.vue"\)/.test(loaderBlock) &&
    /showsHere\('chess'\)/.test(hudSrc) &&
    /<ChessDex\b/.test(hudSrc) &&
    /\n\s+standalone\r?\n/.test(hudSrc) &&
    /dataApi\.garrisons\(\)/.test(hudSrc) &&
    /export function groupChess/.test(chessKernel) &&
    /if \(!c\.charId \|\| !c\.charName\) continue/.test(chessKernel) &&
    /export function parseGarrisonDesc/.test(chessKernel) &&
    /卫戍特质/.test(chessSrc) &&
    /tierFilter/.test(chessSrc) &&
    /基础面板/.test(chessSrc) &&
    /dataApi\.operatorStats\(\)/.test(chessSrc) &&
    /effectiveTalents/.test(chessSrc) &&
    /class="skill-tile"/.test(chessSrc) &&
    /\/skill\/\$\{s\.iconId\}\.png/.test(chessSrc) &&
    /sp-start\.png/.test(chessSrc) &&
    /class="opt-k">养成/.test(chessSrc) &&
    /class="opt-k">模组/.test(chessSrc) &&
    /const moduleOptions = computed/.test(chessSrc) &&
    /const moduleIdSel = ref\(""\)/.test(chessSrc) &&
    /const moduleLevel = computed/.test(chessSrc) &&
    !/piece\.chessId/.test(chessSrc) &&
    !/（证章）/.test(chessSrc) &&
    /"精二60级"/.test(chessKernel) &&
    /roundHalfEven/.test(chessSrc) &&
    /typeof v === "number" \? v : 3/.test(chessSrc) &&
    /saveChessBonus/.test(read("src", "api.ts")) &&
    /fn save_chess_bonus/.test(read("src-tauri", "src", "lib.rs")) &&
    /"chess-bonus"/.test(hudSrc) &&
    !/class="facts"|shopText/.test(chessSrc),
);
check(
  "棋子图鉴按盟约过滤：核心 / 附加两组 + 无核心，附加去掉绝技、组内取交集（ADR-0092 §8）",
  // 口径在纯内核里，组件只画
  /export function filterChessRows/.test(chessKernel) &&
    /export function hasCoreBond/.test(chessKernel) &&
    /isCoreBondId/.test(chessKernel) &&
    // 组内多选 = 交集（要同时具备）：两段都是 every，不是 some
    /!f\.cores\.every\(\(id\) => bonds\.includes\(id\)\)/.test(chessKernel) &&
    /!f\.adds\.every\(\(id\) => bonds\.includes\(id\)\)/.test(chessKernel) &&
    !/bonds\.some\(\(id\) => (cores|adds)\.has\(id\)\)/.test(chessKernel) &&
    // 分组与顺序跟「盟约」页同源（kit），组件里不另写一份判据
    /bondGroupOf\(b\) === "core"/.test(hudSrc) &&
    /bondsInDisplayOrder/.test(hudSrc) &&
    // 绝技本季 0 名干员：不进附加组
    /CHESS_ADD_SKIP = new Set\(\["suntShip"\]\)/.test(hudSrc) &&
    // 无核心是这一维的另一端：选它会清掉具体阵营，选具体阵营也会撤掉它
    /function toggleChessNoCore/.test(hudSrc) &&
    /function pickChessCore/.test(hudSrc) &&
    /if \(chessNoCore\.value\) chessCore\.value = \[\]/.test(hudSrc) &&
    // 筛选值由外壳持有，组件是受控的
    /:cores="chessCore"/.test(hudSrc) &&
    /:adds="chessAdd"/.test(hudSrc) &&
    /:no-core="chessNoCore"/.test(hudSrc) &&
    // 组内多选：togglePick 收数组
    /function togglePick\(list: string\[\], id: string\): string\[\]/.test(hudSrc) &&
    // 一键清空（工具栏上，筛出来 0 个时也点得到）
    /function clearChessFilter/.test(hudSrc) &&
    // 展开面板换行、不横滚，而且是**筛选条的第二行**（ADR-0141）：`flex-basis: 100%` + 夹在
    // `.ia-filters` 里面（chipgroup 收完紧跟筛选条自己的 `</div>`，然后才是 ChessDex）
    /\.ia-chipgroup \{[^}]*flex: 1 1 100%;/.test(hudSrc) &&
      /\.ia-chipgroup \{[^}]*flex-wrap: wrap;/.test(hudSrc) &&
      !/\.ia-chipgroup \{[^}]*position: sticky;/.test(hudSrc) &&
      /<\/div>\n        <\/div>\n        <ChessDex/.test(hudSrc),
);

// ── 4. 命令面：前端声明 ↔ Rust 注册 ──
const libSrc = read("src-tauri", "src", "lib.rs");
const apiSrc = read("src", "api.ts");
const handler = libSrc.match(/generate_handler!\[([\s\S]*?)\]\)/)?.[1] ?? "";
// handler 里带模块前缀（`hud::resize_hud`），比较时取最后一段
const registered = handler.split(/[,\s]+/).filter(Boolean).map((s) => s.split("::").pop());
const apiCommands = [...apiSrc.matchAll(/invoke<[^>]*>\("([a-z_]+)"/g)].map((m) => m[1])
  .concat([...apiSrc.matchAll(/invoke\("([a-z_]+)"/g)].map((m) => m[1]));
check(
  "api.ts 里调用的每条命令都在 Rust 的 generate_handler 里注册了",
  apiCommands.every((c) => registered.includes(c)),
  apiCommands.filter((c) => !registered.includes(c)).join(","),
);
// ADR-0091 删掉的那一整套：布局 / 浮窗 / 宽度三档 —— 命令、配置字段、前端 API 必须一起没了，
// 否则「界面上没入口、后端还留着一条」这种半拆状态能活很久。
const configRs = read("src-tauri", "src", "config.rs");
const typesSrc = read("src", "types.ts");
check(
  "ADR-0091：布局 / 浮窗 / 宽度三档那套（命令 + 配置字段 + 前端 API）全线删除",
  ["set_hud_width", "save_hud_layout", "resize_hud_pane", "dock_hud_pane", "hud_layout_snapshot"].every(
    (c) => !registered.includes(c) && !apiSrc.includes(`"${c}"`) && !new RegExp(`fn ${c}\\(`).test(hudRs),
  ) &&
    !/hud_layout|hud_pane_pos|hud_width/.test(configRs) &&
    !/hudLayout|hudPanePos|hudWidth/.test(typesSrc) &&
    !/hudLayout|hudPanePos|hudWidth/.test(apiSrc) &&
    !/saveHudLayout|dockHudPane|resizeHudPane|HUD_WIDTH_PRESETS|normalizeHudWidth/.test(sectionsSrc) &&
    !/saveHudLayout|dockHudPane|resizeHudPane|HUD_WIDTH_PRESETS|normalizeHudWidth/.test(hudSrc),
);
// 信息窗的位置与尺寸（ADR-0091 §5）：两条后端落盘，`save_config` 的 keep 必须保住它们 ——
// 两个窗口各有一份内存配置副本，谁存一次都不能把对方的尺寸抹回默认。
check(
  "信息窗位置与尺寸：hud_info_pos / hud_info_size + save_config keep + Resized 事件落盘",
  /pub hud_info_pos: Option<PetPos>/.test(configRs) &&
    /pub hud_info_size: Option<PetSize>/.test(configRs) &&
    /cur\.hud_info_pos = keep\.2/.test(libSrc) &&
    /cur\.hud_info_size = keep\.3/.test(libSrc) &&
    /WindowEvent::Resized\(size\)/.test(libSrc) &&
    /pub fn note_info_resized/.test(hudRs) &&
    /fn plan_info\(/.test(hudRs),
);
check(
  "记录板的 ✕ = 退出进程（close_hud 是 app.exit(0)，不是 hide）",
  /fn close_hud\(app: tauri::AppHandle\) \{[\s\S]{0,200}?app\.exit\(0\)/.test(libSrc),
);

// ── 4c. 路线覆盖层（ADR-0071）──
const overlayRs = read("src-tauri", "src", "overlay.rs");
check(
  "覆盖层：hud-overlay 窗 + 四条命令注册 + 点击穿透 + 按 Arknights 客户区摆位 + 1 s 跟随",
  /const OVERLAY_LABEL: &str = "hud-overlay"/.test(overlayRs) &&
    ["show_route_overlay", "hide_route_overlay", "route_overlay_state", "route_overlay_rect"].every((c) =>
      registered.includes(c),
    ) &&
    /set_ignore_cursor_events\(true\)/.test(overlayRs) &&
    /GetClientRect/.test(overlayRs) &&
    /ClientToScreen/.test(overlayRs) &&
    /Arknights/.test(overlayRs) &&
    /from_millis\(1000\)/.test(overlayRs),
);
const overlayVue = read("src", "components", "StageOverlay.vue");
check(
  "覆盖层消费端：只认底图像素 + 机位单应（归一化），自己不吃鼠标",
  /route-overlay/.test(overlayVue) &&
    /pointer-events:\s*none/.test(overlayVue) &&
    /homography/.test(overlayVue) &&
    /innerWidth/.test(overlayVue) &&
    /routeOverlayState/.test(overlayVue),
);
// 机位单应（ADR-0071）已由 ADR-0199 删除：覆盖层改解析投影。这里只钉住「旧常量别再回来」。
const calibSrc = read("src", "stageCalibrations.ts");
check(
  "旧相位单应已下线：不再导出 OVERLAY 常量、不再有 overlayHomography()（ADR-0199）",
  !/export const ACT3_OVERLAY_HOMOGRAPHY/.test(calibSrc) &&
    !/function overlayHomography\(/.test(hudSrc) &&
    !/act3OverlayHomography/.test(hudSrc),
);
check(
  "飞行卡片上的「路线」入口：详情卡与上屏共用 routesOfEnemy，载荷走 showRouteOverlay",
  /function routesOfEnemy\(/.test(hudSrc) &&
    /routesOfEnemy\(detailId\.value\)/.test(hudSrc) &&
    /function overlayPayloadFor\(/.test(hudSrc) &&
    /api\.showRouteOverlay\(payload\)/.test(hudSrc) &&
    /api\.hideRouteOverlay\(\)/.test(hudSrc) &&
    /class="st-route"/.test(hudSrc) &&
    /flyOf\(c\.id\) === true/.test(hudSrc),
);
check(
  "标定兜底：savedCorners 先 config 后代码常量（同键覆盖）",
  /flatCorners\(config\.act3StageCalibrations\?\.\[key\]\) \?\?/.test(hudSrc) &&
    /flatCorners\(ACT3_STAGE_CALIBRATIONS\[key\]\)/.test(hudSrc) &&
    /import \{[^}]*ACT3_STAGE_CALIBRATIONS[^}]*\} from "\.\.\/stageCalibrations"/.test(hudSrc),
);
// 标定数据（ADR-0071）：10 组常规场地四角，每组 8 个数 —— 键必须与底图清单的地形一一对应。
// 放在 `src/` 而不是 `public/`：后者是 `pnpm data` 的产物、不入库，人工标定放那儿会丢。
{
  const calibSrc = read("src", "stageCalibrations.ts");
  const pairs = [...calibSrc.matchAll(/"([a-z]\d{2})-1":\s*\[([^\]]*)\]/g)];
  const nums = (s) => s.split(",").map((x) => x.trim()).filter(Boolean).map(Number);
  check(
    "标定数据：10 组常规场地四角，每组 8 个有限数（src/stageCalibrations.ts，ADR-0071）",
    pairs.length === 10 &&
      pairs.every((m) => {
        const v = nums(m[2]);
        return v.length === 8 && v.every((n) => Number.isFinite(n));
      }),
    `${pairs.length} 组`,
  );
  if (exists("public", "data", "autochess_stage_images.json")) {
    const stageImgs = JSON.parse(read("public", "data", "autochess_stage_images.json"));
    const want = (stageImgs.battlefields ?? []).map((b) => b.terrainId);
    check(
      "标定数据的键与底图清单的地形一一对应（不多不少）",
      JSON.stringify(pairs.map((m) => m[1]).sort()) === JSON.stringify(want.slice().sort()),
      `${pairs.length} / ${want.length}`,
    );
  }
}

// ── 4b. 对局历史（ADR-0065）：只读 + 认文件不认路径 + 索引同步 ──
const histRs = read("src-tauri", "src", "history.rs");
check(
  "盟约层数探针：Rust 每拍攒服务端那份 bonds，命令注册，界面有入口",
  /fn capture_prep_bonds/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /fn prep_bonds_of_entry/.test(read("src-tauri", "src", "memrounds.rs")) &&
    // 五个槽：`stackCnt@0x14 / stackTmpCnt@0x18 / charCnt@0x1C / isActive@0x20`
    /stackTmpCnt@0x18/.test(read("src-tauri", "src", "memrounds.rs")) &&
    registered.includes("prep_bonds_probe") &&
    /prepBondsProbe: \(\) => invoke<PrepBondProbe>\("prep_bonds_probe"\)/.test(read("src", "api.ts")) &&
    /runPrepProbe/.test(hudSrc) &&
    /class="dbg-text dbg-probe"/.test(hudSrc),
);
check(
  "层数进记录：Rust 导出 bondLayers，界面按 identifier 翻成 bondId 后画层数",
  /pub bond_layers: Vec<RecBondLayer>/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /fn prep_bond_layers/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /bond_layers: prep_bond_layers\(self\.key\)/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /bondLayers\?: RecBondLayer\[\]/.test(read("src", "liveRounds.ts")) &&
    /bondIdent/.test(read("src", "hudRecords.ts")) &&
    /layersByRound/.test(read("src", "hudRecords.ts")),
);
check(
  "盟约层数探针自己写 app.log（[prep-bonds]）：首拍即写、末拍在回合推进 / 落盘时刷",
  /const PREP_BONDS_TAG: &str = "\[prep-bonds\]"/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /fn flush_prep_bonds\(app: &tauri::AppHandle\)/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /flush_prep_bonds\(app\);/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /槽位普查/.test(read("src-tauri", "src", "memrounds.rs")),
);
check(
  "链上状态有、服务端状态对象没扫到：15 s 后重扫一次（R1 层数 / 权威出怪读不到）",
  /no_server_status_ticks/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /对局还在但没扫到服务端状态/.test(read("src-tauri", "src", "memrounds.rs")),
);
check(
  "扫到多个 AutoChessBattleSceneStatus：先对客户端链上阶段头（state/round/forceEndTs）",
  /fn read_chain_head/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /let chain_head = sd\b/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /\.and_then\(\|sd\| read_chain_head\(handle, sd\)\)/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /let matches_chain = \|st: &LiveStatus\|/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /st\.force_end >= status_now - 5/.test(read("src-tauri", "src", "memrounds.rs")),
);
check(
  "历史四条命令都在命令表里（list / get / delete / reveal）",
  ["history_list", "history_get", "history_delete", "history_reveal"].every((c) =>
    new RegExp(`fn ${c}\\(`).test(histRs) && registered.includes(c),
  ),
);
check(
  "历史只认文件名：白名单挡掉分隔符 / 冒号 / `..`，路径再验一次父目录",
  /fn is_match_file\(name: &str\) -> bool/.test(histRs) &&
    /starts_with\("match-"\)/.test(histRs) &&
    /contains\("\.\."\)/.test(histRs) &&
    /fn match_path_in\(dir: &Path, file: &str\)/.test(histRs) &&
    /path\.parent\(\) != Some\(dir\)/.test(histRs),
);
check(
  "历史不占主线程（spawn_blocking）+ 摘要按 mtime/size 缓存",
  (histRs.match(/spawn_blocking/g) ?? []).length >= 4 &&
    /struct Cached \{[\s\S]{0,120}mtime: i64[\s\S]{0,40}size: u64/.test(histRs),
);
check(
  "删一份就摘掉 saved-seeds.tsv 那一行（纯函数 index_without），不重写别的行",
  /fn index_without\(text: &str, target: &Path\) -> String/.test(histRs) &&
    /saved-seeds\.tsv/.test(histRs) &&
    /if path == want \{\s*\n\s*continue;/.test(histRs),
);
const histKernel = read("src", "matchHistory.ts");
check(
  "前端内核：按天分组 / 结束方式 / 漏怪同记录板口径 / 落盘 JSON 还原成卡片输入",
  ["groupByDay", "resultOf", "leaksOf", "matchSourceOf", "sortMatches", "stampOf"].every((f) =>
    new RegExp(`export function ${f}\\(`).test(histKernel),
  ) &&
    /所有玩家所有回合相加/.test(histKernel) &&
    /status\.escaped/.test(histKernel),
);
const recKernel = read("src", "hudRecords.ts");
check(
  "等级变体（溃心领域-4 级 之类）按效果名对回策略名，撞名不猜",
  /bandByEffectName/.test(hudSrc) &&
    /e && !e\.bandId \? bandByEffectName\.get/.test(hudSrc) &&
    /bandByEffectName\.has\(key\) \? null : b/.test(hudSrc) &&
    /策略名/.test(read("src", "hudRecords.ts")),
);
check(
  "卡头始终写初始策略；局中变化只用 ⇄ 标注；时间线以初始策略开头，第一回合的复制也算变化点",
  /const headerBandId = p\.band \?\? latest\?\.band \?\? null/.test(recKernel) &&
    /永远是初始策略/.test(recKernel) &&
    !/isTemplateBand/.test(recKernel) &&
    /bandPointsOf\(p\.bands, p\.band, look\)/.test(recKernel) &&
    /let lastBand: string \| null = chosen \?\? null/.test(recKernel) &&
    /for \(let i = 0; i < view\.bandPoints\.length; i\+\+\)/.test(recKernel),
);
const histListSrc = read("src", "components", "HistoryList.vue");
check(
  "历史列表：读写走三条命令、两步确认删除、行内没有输入框（窗口 focusable:false）",
  /api\.historyList\(\)/.test(histListSrc) &&
    /api\.historyDelete\(/.test(histListSrc) &&
    /api\.historyReveal\(/.test(histListSrc) &&
    /pendingDelete/.test(histListSrc) &&
    !/<input|<textarea/.test(histListSrc),
);
check(
  "历史不再按单份文件「定位」：行内只剩整行 / 删除，目录入口留在列表底部（ADR-0108）",
  !/reveal\(m\.file\)/.test(histListSrc) &&
    !/在资源管理器里定位 \$\{m\.file\}/.test(histListSrc) &&
    /api\.historyReveal\(null\)/.test(histListSrc),
);
check(
  "历史导航（ADR-0109 / ADR-0177）：记录页只剩列表 → 详情两层，没有「本局」视图",
  !/ia-seg/.test(hudSrc) &&
    /const recView = ref<"list" \| "detail">\("list"\)/.test(hudSrc) &&
    /<HistoryList\s+v-if="recView === 'list'"/.test(hudSrc) &&
    /v-for="p in recViews"/.test(hudSrc) &&
    /v-if="recView === 'detail'"[\s\S]{0,160}返回列表/.test(hudSrc) &&
    /@click="openHistoryList"/.test(hudSrc) &&
    !/rec-hist-entry/.test(hudSrc) &&
    !/backToLive/.test(hudSrc) &&
    !/recView === 'live'/.test(hudSrc) &&
    /class="ia-h1">历史记录</.test(hudSrc) &&
    /ADR-0065/.test(hudSrc),
);
check(
  "历史列表（ADR-0109 / ADR-0110 / ADR-0114）：时间 / 策略图标 / 首领 / 特训，首领与特训各占一行、类型图标 18px",
  /class="hist-time"/.test(histListSrc) &&
    /function myBandOf\(/.test(histListSrc) &&
    /<BandIcon/.test(histListSrc) &&
    /:icon-id="myBandOf\(m\)\?\.iconId"[\s\S]{0,160}:size="56"/.test(histListSrc) &&
    /class="hist-body"/.test(histListSrc) &&
    /class="hist-facts"/.test(histListSrc) &&
    /class="hist-types"/.test(histListSrc) &&
    /<BossGlyph kind="boss" \/>/.test(histListSrc) &&
    /<BossGlyph kind="hidden" \/>/.test(histListSrc) &&
    /kind="type" :name="t\.icon" :size="18"/.test(histListSrc) &&
    /class="hist-fact hidden"/.test(histListSrc) &&
    !/class="hist-strat/.test(histListSrc) &&
    !/种子 \{\{/.test(histListSrc) &&
    !/隐秘 \{\{/.test(histListSrc),
);
check(
  "策略图标（ADR-0114）：BandIcon 直接读 /ui/autochess/band/<bandIconId>.png（dev 下走 /public 避开 Vite 缓存），缺图退首字",
  /import\.meta\.env\.DEV \? "\/public" : ""/.test(read("src", "components", "BandIcon.vue")) &&
    /\/ui\/autochess\/band\/\$\{props\.iconId\}\.png/.test(read("src", "components", "BandIcon.vue")) &&
    /@error="failed = true"/.test(read("src", "components", "BandIcon.vue")) &&
    /我的策略：/.test(read("src", "components", "BandIcon.vue")),
);
check(
  "历史详情头（ADR-0109 / ADR-0110 / ADR-0165）：时间 / 奖杯 / 首领 / 隐藏首领 / 特训都上图标，模式写进末行、种子不上屏",
  /class="rdh-when"/.test(hudSrc) &&
    /<TrophyBadge v-if="recTrophy"/.test(hudSrc) &&
    /class="rdh-fact/.test(hudSrc) &&
    /class="rdh-type"/.test(hudSrc) &&
    /class="rdh-map"/.test(hudSrc) &&
    /<BossGlyph v-else kind="hidden"/.test(hudSrc) &&
    /rdh-fact-btn/.test(hudSrc) &&
    /histBossEnemyId/.test(hudSrc) &&
    /histMetaLine/.test(hudSrc) &&
    /histModeName/.test(hudSrc) &&
    !/种子 \$\{/.test(hudSrc) &&
    !/隐秘 \{\{/.test(hudSrc),
);
check(
  "历史详情头的战场（ADR-0113）：取常规场地底图（index 1）做缩略图，放在首领 / 特训右侧",
  /class="rdh-body"/.test(hudSrc) &&
    /class="rdh-left"[\s\S]{0,4000}class="rdh-map"/.test(hudSrc) &&
    /const histField = computed\(\(\) => \{[\s\S]{0,300}f\.index === 1/.test(hudSrc) &&
    /\/stage-act3\/\$\{histField\.value\.file\}/.test(hudSrc) &&
    /histFieldUrl/.test(hudSrc),
);
check(
  "历史列表条目精简（ADR-0111）：不画玩家 / 血量 / 战场 / 规模 / 结算，删除占右上角",
  !/playersLineOf|playersTipOf|lineOf\(m\)/.test(histListSrc) &&
    !/class="hist-res"|class="hist-who"|class="hist-meta"|class="hist-sub"/.test(histListSrc) &&
    /class="hist-top"[\s\S]{0,900}@click\.stop="askDelete\(m\)"/.test(histListSrc) &&
    /class="hist-bad"/.test(histListSrc),
);
check(
  "历史列表不再套内层滚动（ADR-0112）：列表不设 max-height / overflow，唯一滚动条是信息窗 .ia-body",
  !/\.hist-list \{[^}]*max-height/.test(histListSrc) &&
    !/\.hist-list \{[^}]*overflow-y/.test(histListSrc) &&
    !/hist-list::-webkit-scrollbar/.test(histListSrc) &&
    /\.hud\.info > \.ia-body \{[^}]*overflow-y: auto;/.test(hudSrc),
);
check(
  "首领徽记（ADR-0110）：按源图包围盒裁到同一个 18×18 盒里，不再直接用整张带光晕的贴图",
  /const CROP: Record<"boss" \| "hidden", Crop>/.test(read("src", "components", "BossGlyph.vue")) &&
    /\{ w: 61, h: 64, x: 14, y: 17, cw: 33, ch: 33 \}/.test(read("src", "components", "BossGlyph.vue")) &&
    /\{ w: 64, h: 62, x: 16, y: 18, cw: 31, ch: 28 \}/.test(read("src", "components", "BossGlyph.vue")),
);
// 旧排期链路已删（ADR-0209）：只留 LoadingReadyUp 整局表 + 当前回合权威行
const memSrc = read("src-tauri", "src", "memrounds.rs");
const snapshotSrc = read("src-tauri", "src", "snapshot.rs");
check(
  "旧排期链路已删：不再扫堆 15 回合 / 累计合并 / 宿主探针（ADR-0209）",
  ["merge_round_snapshot", "read_snapshot", "rows_weak_identity", "pick_anchor_group", "probe_schedule_host_impl", "schedule_table_diff_lines"].every(
    (f) => !new RegExp(`fn ${f}\\(`).test(memSrc),
  ) &&
    !/rounds_host_probe/.test(read("src-tauri", "src", "lib.rs")) &&
    !/dump_round_rows/.test(read("src-tauri", "src", "lib.rs")) &&
    /fn try_lru_schedule/.test(memSrc) &&
    /fn read_status_round_enemies/.test(memSrc) &&
    /fn display_round_of/.test(memSrc) &&
    /ADR-0209/.test(read("docs/adr", "0209-delete-old-schedule-path.md")),
);
// 四维采样走指针链（ADR-0070）：从服务端状态对象取 Scheduler，失败才退回类名扫 / 扫堆
check(
  "四维采样走指针链（Scheduler.m_managedWaveEnemies，找不到才退回扫堆）",
  /fn find_scheduler\(/.test(memSrc) &&
    /fn scheduler_from_center\(/.test(memSrc) &&
    /scheduler_from_center\(proc\.handle, center, cls\)/.test(memSrc) &&
    /fn scheduler_enemies\(/.test(memSrc) &&
    /fn looks_like_enemy_list\(/.test(memSrc) &&
    /sched \+ 0xC0/.test(memSrc) &&
    /链=\{beat_chain\}/.test(memSrc),
);
// Snapshot / 排期冻结：行为由 snapshot.rs 单测覆盖（cargo test）；这里只锁模块接线（ADR-0213）
check(
  "Snapshot / 排期冻结由 snapshot.rs 拥有，行为由 cargo test 覆盖（ADR-0213）",
  /pub\(crate\) fn apply_schedule\(/.test(snapshotSrc) &&
    /pub\(crate\) fn frozen_for\(/.test(snapshotSrc) &&
    /crate::snapshot::apply_schedule\(/.test(memSrc) &&
    /ADR-0213/.test(read("docs/adr", "0213-snapshot-lifecycle-module.md")),
);
// 服务端批次按**行自己的回合**归位（ADR-0090）：换回合前客户端会先把下一回合的行填进
// `status.roundEnemies`，整批算当前回合会把本回合的类型整份替换掉 —— 2026-12-05 实机 R14 的
// FLY（妖怪MKII×14）被 R15 的 REFLECTION（深池侦察犬×30）顶掉，计数成了「飞行 2/3、折射 4/3」。
check(
  "服务端批次按行自己的回合归位（不再整批算当前回合，ADR-0090）",
  /fn read_status_round_enemies\(h: w::Handle, va: usize\) -> BTreeMap<u32, Vec<LiveRound>>/.test(memSrc) &&
    /fn auth_rows_of_round\(/.test(memSrc) &&
    /out\.entry\(round as u32\)\.or_default\(\)\.push\(LiveRound/.test(memSrc) &&
    /auth_rows_of_round\(&status_rounds, cur_round\)/.test(memSrc) &&
    /排期：服务端批次里混着/.test(memSrc) &&
    /ADR-0090/.test(memSrc),
);
// 棋盘四角「角格中心」修正 + 机位单应分相位（ADR-0079）：
// 十组四角必须与修正后的数值一致（m05-1 为首要验收场地），三份相位单应都要在。
const calSrc = read("src", "stageCalibrations.ts");
check(
  "棋盘标定：四角是「格索引 → 格中心」，只服务底图预览（ADR-0079 / ADR-0199）",
  /"m05-1": \[264, 115, 712, 109, 755, 320, 226, 315\]/.test(calSrc) &&
    /"m11-1": \[239, 169, 666, 171, 705, 366, 204, 367\]/.test(calSrc) &&
    !/export const ACT3_OVERLAY_HOMOGRAPHY/.test(calSrc),
);
// 机位按相位选单应（ADR-0079 / ADR-0139）：相位主判据是相机档位枚举，位姿学习表只在档位读不到时
// 兜底；兜底链的最后两档仍是 `state` 4~6 与「商店开」。档位不再按具体值写表（那套按 m01 硬编的
// `1/2/5/6/23/24` 在 m06 上翻过车），改成按枚举组判定。
check(
  "覆盖层相位判定（档位组优先、位姿→state→商店开 兜底，ADR-0079 / ADR-0139）",
  /function overlayPhase\(\): PhaseKey \| null/.test(hudSrc) &&
    /st >= 4 && st <= 6/.test(hudSrc) &&
    !/const POS_TYPE_PHASE/.test(hudSrc) &&
    /const cameraPosType = ref<number \| null>\(null\)/.test(hudSrc) &&
    // 人工兜底（ADR-0083）：自动判不出来时能手动指定相位；四个直选按钮 + 当前档金框，
    // 手动指定 / 位姿学习已随旧链路删除（ADR-0199）：相位只剩「档位 → state 兜底」
    !/const phasePick = ref/.test(hudSrc) &&
    !/const POSE_MEM_KEY/.test(hudSrc) &&
    !/function phaseByPose\(/.test(hudSrc) &&
    /await refreshCameraState\(\)/.test(hudSrc) &&
    /cameraPose: \(\) => invoke<number\[\] \| null>\("camera_pose"\)/.test(read("src", "api.ts")) &&
    /fn camera_pose\(\) -> Option<\[f32; 3\]>/.test(read("src-tauri", "src", "lib.rs")) &&
    /pub fn camera_pose\(\) -> Option<\[f32; 3\]>/.test(memSrc) &&
    /from_millis\(250\)/.test(memSrc) &&
    // 机位读取失败不许拖死点击（Vite 旧模块那次就是这么静默的）
    /typeof api\.cameraPose !== "function"/.test(hudSrc) &&
    /\[phase\] 读机位失败（覆盖层照常画）/.test(hudSrc) &&
    // 真实飞行路线也留一行诊断（与棋盘格同一套字段，带档位名）
    /\[route\] id=\$\{id\} stage=\$\{payload\.stageKey\} phase=\$\{overlayPhase\(\) \?\? "none"\}/.test(hudSrc),
);
// 相机档位（ADR-0081 / ADR-0082）：`AutoChessCameraPlugin.m_positionType` 实机在 `+0x3C`
// （dump 写的 `+0x4C` 那一格实机是指针高 32 位、恒 0）。**做成命令而不是快照字段**：
// 快照只有内存扫描在跑时才更新，单人局没有 `300`、扫描不开，字段写法永远拿不到值。
check(
  "相机档位走命令现读（准备阶段分商店开 / 关，ADR-0081 / ADR-0082）",
  /pub fn camera_position_type\(\) -> Option<i32>/.test(memSrc) &&
    /static CAM_POS_TYPE: std::sync::atomic::AtomicI32/.test(memSrc) &&
    /w::rd_i32\(h, plug \+ 0x3C\)/.test(memSrc) &&
    /posType=\{pt\}/.test(memSrc) &&
    !/pub camera_position_type: Option<i32>/.test(memSrc) &&
    /fn camera_position_type\(\) -> Option<i32>/.test(read("src-tauri", "src", "lib.rs")) &&
    /net_state,\s*\n\s*camera_position_type,/.test(read("src-tauri", "src", "lib.rs")) &&
    /cameraPositionType: \(\) => invoke<number \| null>\("camera_position_type"\)/.test(read("src", "api.ts")) &&
    /posType=\$\{cameraPosType\.value/.test(hudSrc),
);
// 测试路线按钮（ADR-0080）：飞行怪不是每局都有，内存转储区头部要有「路线测试」入口，
// 画一条不依赖内存的合成路线（飞行虚线 + 地面实线）用来核对覆盖层与棋盘。
check(
  "内存转储区有「路线测试」按钮：不依赖飞行怪也能验覆盖层（ADR-0080 / ADR-0199）",
  /const TEST_ROUTE_ID = "__test__"/.test(hudSrc) &&
    /async function testOverlayPayload\(\): Promise<\{ payload: RouteOverlayPayload; board: ProjectedBoard \} \| null>/.test(hudSrc) &&
    /async function toggleTestRoute\(\)/.test(hudSrc) &&
    /@click="toggleTestRoute"/.test(hudSrc) &&
    /dashed: true/.test(hudSrc) &&
    /\[\[c - 0\.5, -0\.5\]/.test(hudSrc) &&
    /dashed: false/.test(hudSrc),
);
// 换局水位线（ADR-0072）：上一局结算后 `AutoChessBattleSceneStatus` 还活着（state=7 round=15），
// 不能拿它当本局身份 —— 缓存校验 / 扫描的身份判定 / poll 读数三处必须同一条判据。
const memWatermark = read("src-tauri", "src", "memrounds.rs");
check(
  "换局水位线：上一局的 status 不算本局（缓存 / 扫描 / poll 三处统一，ADR-0072）",
  /static MATCH_START_AT/.test(memWatermark) &&
    /fn scene_at\(\)/.test(read("src-tauri", "src", "netsniff.rs")) &&
    /netsniff::scene_at\(\)/.test(memWatermark) &&
    /fn status_before_match\(state: i32, force_end: i64, now: i64, match_start: i64\)/.test(memWatermark) &&
    /MATCH_START_AT\.store\(at as i64/.test(memWatermark) &&
    /状态对象是上一局的/.test(memWatermark) &&
    /f\.status_addr = None;/.test(memWatermark) &&
    /上一局的结算对象不算本局/.test(memWatermark),
);
check(
  "空结算日志限流：同一个 startedAt 只写一行（不再每 500 ms 刷）",
  /LAST_EMPTY_SETTLE/.test(memWatermark) &&
    /LAST_EMPTY_SETTLE\.swap\(started_at/.test(memWatermark),
);
// 相机位姿探针（ADR-0073 / 0075 / 0077 / 0078）：覆盖层的机位改由游戏自己的相机位姿推导。
// 2026-12-03 22:4x 独立探针（`.dev/memprobe`）实测：偏移没变（0xD8 / 0xE4 / 0xF4，四元数平方和
// = 1.000、fov = 40.0），但**实例只能从插件链认**（`AutoChessCameraPlugin@+0x18` → 相机本体），
// 换档触发改成「位姿变了」。
check(
  "相机位姿探针：插件链认相机 + 位姿变即记（ADR-0073 / 0075 / 0077 / 0078）",
  /fn maybe_probe_camera\(/.test(memWatermark) &&
    /class_from_name_near\(h, &all, "AutoChessCameraPlugin"\)/.test(memWatermark) &&
    /all\.extend_from_slice\(&w::regions_module\(h\)\)/.test(memWatermark) &&
    /\[camera\] 深查：全量再补/.test(memWatermark) &&
    /static CAM_LAST_DEEP_MS/.test(memWatermark) &&
    /instances_of_any\(h, &heap, &plug_cls, 4096\)/.test(memWatermark) &&
    // 反查链（ADR-0085）：从 CameraController 的 `+0xC8` 拿插件地址
    /class_from_name_near\(h, &all, "CameraController"\)/.test(memWatermark) &&
    /\[camera\] 反查命中 相机=/.test(memWatermark) &&
    /w::rd_u64\(h, plug \+ 0x18\) == Some\(ca as u64\)/.test(memWatermark) &&
    // 反查的类名查找也要有全量兜底；名字解析不出来时不算反证
    /ctrl_cls = class_from_name\(h, &all, "CameraController"\)/.test(memWatermark) &&
    /backup == pl/.test(memWatermark) &&
    /None => true,/.test(memWatermark) &&
    /pl \+ 0x18/.test(memWatermark) &&
    /quatNorm/.test(memWatermark) &&
    /camRefs/.test(memWatermark) &&
    /不在对局里也定位/.test(memWatermark) &&
    /fn layout_line\(/.test(memWatermark) &&
    /\[camera\] 候选 插件=0x\{pl:X\}/.test(memWatermark) &&
    /m_cacheCameraPos/.test(memWatermark) &&
    /0xD8/.test(memWatermark) &&
    /0xE4/.test(memWatermark) &&
    /0xF4/.test(memWatermark) &&
    /\[camera\] \{tag\} pos=/.test(memWatermark),
);
// 相机取证（ADR-0197）：换档 settle 那一拍把 `m_option` 全表 + 地图原点 / 缩放摊出来，
// 供离线解「格 → 屏幕」的解析投影。摊日志只在 debug 构建跑。
check(
  "相机取证：`m_option` 每档机位表 + `m_originPos` / `m_overrideScale`（ADR-0197）",
  /\[camera-opt\] posType=/.test(memWatermark) &&
    /fn dump_camera_frame\(/.test(memWatermark) &&
    /fn camera_option_entries\(/.test(memWatermark) &&
    /plug \+ 0x30/.test(memWatermark) &&
    /f\(0x90\)/.test(memWatermark) &&
    /i\(0x9C\)/.test(memWatermark) &&
    /i\(0xBC\)/.test(memWatermark) &&
    /0x1C/.test(memWatermark) &&
    /fn camera_option_raw\(/.test(memWatermark) &&
    /fn camera_ctrl_raw\(/.test(memWatermark) &&
    /debug_assertions/.test(memWatermark) &&
    /dump_camera_frame\(app, h, addr, plug, &cur, &rows\)/.test(memWatermark),
);
// 机位表 release 也要读（ADR-0194）：解析投影是唯一路径，表只在 debug 构建里读 =
// 发行版 `camera_projection_state().option` 恒为 None、覆盖层一行都画不出来。
check(
  "机位表与构建无关地读进来，只有摊日志留在 debug（ADR-0194）",
  /let rows = camera_option_entries\(h, plug\);/.test(memWatermark) &&
    /\*CAM_OPTIONS\.lock\(\)[\s\S]{0,120}= rows\.clone\(\);/.test(memWatermark) &&
    !/#\[cfg\(all\(target_os = "windows", debug_assertions\)\)\]\s*\nfn camera_option_entries\(/.test(memWatermark) &&
    /#\[cfg\(target_os = "windows"\)\]\s*\nfn camera_option_entries\(/.test(memWatermark) &&
    /#\[cfg\(target_os = "windows"\)\]\s*\nfn try_option_entries\(/.test(memWatermark),
);
// 覆盖层走解析投影（ADR-0199）：解析投影是唯一路径，旧标定不再参与屏幕投影。
const projSrc = read("src", "cameraProjection.ts");
check(
  "覆盖层走解析投影：modelHomography + 格坐标载荷（ADR-0199）",
  /export function modelHomography\(/.test(projSrc) &&
    /export function projectGrid\(/.test(projSrc) &&
    /export const CAMERA_A/.test(projSrc) &&
    /export const CAMERA_B/.test(projSrc) &&
    /export const CAMERA_F/.test(projSrc) &&
    /export const CAMERA_CX/.test(projSrc) &&
    /export const CAMERA_CY/.test(projSrc) &&
    /export const CAMERA_K/.test(projSrc) &&
    /async function overlayPayloadFor\(/.test(hudSrc) &&
    /await projectionNow\("route"\)/.test(hudSrc) &&
    /const toPx = \(p: RoutePoint\): \[number, number\] => \[p\.col, p\.row\]/.test(hudSrc) &&
    /imageWidth: 9/.test(hudSrc) &&
    /async function testOverlayPayload\(/.test(hudSrc) &&
    /await overlayPayloadFor\(id\)/.test(hudSrc) &&
    /await testOverlayPayload\(\)/.test(hudSrc),
);
// 场地根候选（ADR-0194 / 2026-12-13 修订）：同一视角家族有四个镜头格锚点，
// 棋盘可能被摆在四个世界位置之一 —— 候选位移从 `m_option` 表现算，落在相机背后 / 屏幕外的否掉。
check(
  "解析投影按「同组四个锚点」试场地根，落在相机背后 / 屏幕外的候选直接否掉（ADR-0194）",
  /export const CAMERA_ARENA_SHIFT/.test(projSrc) &&
    /export interface ArenaCandidate \{/.test(projSrc) &&
    /export function arenaCandidates\(view: CameraView\): ArenaCandidate\[\]/.test(projSrc) &&
    /const anchors = view\.anchors \?\? \[\];/.test(projSrc) &&
    /push\(r\(a\[0\] - minX\), r\(a\[1\] - minY\), "anchor"\)/.test(projSrc) &&
    /export function modelHomographyDetailed\(/.test(projSrc) &&
    /for \(const cand of arenaCandidates\(view\)\) \{/.test(projSrc) &&
    /if \(rel\[2\] <= 1e-6\) return null;/.test(projSrc) &&
    /p\[0\] < -0\.5 \* w \|\| p\[0\] > 1\.5 \* w/.test(projSrc) &&
    /cand: ArenaCandidate;/.test(projSrc) &&
    // 前端要把同组锚点传进来，否则只剩原根 + 兜底常量（2026-12-13 00:06 就是这么漏掉 (0,29) 的）
    /function anchorsOf\(posType: number, options: \[number, number\[\]\]\[\] \| null\)/.test(hudSrc) &&
    /anchorsOf\(cam!\.posType, cam!\.options\)/.test(hudSrc) &&
    /anchors,/.test(hudSrc),
);
// 拿不到解析投影就要留话（ADR-0194 兑现 ADR-0199 §3）：三级原因分开写，
// 不许再出现「点了完全没反应、app.log 里一个字都没有」。
check(
  "解析投影缺输入 / 场地根都不成立 / 敌人没路线 / 覆盖层起不来：各写一行（ADR-0194）",
  /async function projectionNow\(what: string\)/.test(hudSrc) &&
    /\$\{what\}\] 解析投影缺/.test(hudSrc) &&
    /解析投影一个场地根都不成立/.test(hudSrc) &&
    /\[route\] 这个敌人本回合没有可画的路线/.test(hudSrc) &&
    /\[route\] 覆盖层起不来/.test(hudSrc) &&
    /\[route-test\] 覆盖层起不来/.test(hudSrc) &&
    !/const payload = await overlayPayloadFor\(id\);\s*\n\s*if \(!payload\) return;/.test(hudSrc),
);
// 同一句只写一次：准备阶段相机 2 次/秒来回换档，覆盖层跟着重画，失败日志不能每拍一行（8 MB 轮转）。
check(
  "解析投影失败日志按「原因 + 档位」限流，不随换档刷屏（ADR-0194）",
  /const projLogSeen = new Map<string, number>\(\)/.test(hudSrc) &&
    /const PROJ_LOG_AGAIN_MS = 60_000/.test(hudSrc) &&
    /function projLogOnce\(what: string, sig: string, msg: string\)/.test(hudSrc) &&
    /if \(now - last < PROJ_LOG_AGAIN_MS\) return;/.test(hudSrc) &&
    /projLogOnce\(\s*what,\s*`gap:/.test(hudSrc) &&
    /projLogOnce\(\s*what,\s*`arena:/.test(hudSrc),
);
// 「路线」按钮的开关（ADR-0194）：解析投影不读底图四角，别再拿标定当门槛 ——
// 没标定的场地以前连按钮都不画，看着像功能没了。
check(
  "「路线」按钮看「这一回合有关卡数据」，标定只管详情卡的底图预览（ADR-0194）",
  /const overlayReady = computed\(\(\) => !!roundLevel\.value\);/.test(hudSrc) &&
    /flyOf\(c\.id\) === true && overlayReady/.test(hudSrc) &&
    /flyOf\(o\.enemyId\) === true && overlayReady/.test(hudSrc) &&
    /flyOf\(o\.entry\.enemyId\) === true && overlayReady/.test(hudSrc) &&
    !/flyOf\(c\.id\) === true && stageReady/.test(hudSrc),
);
// 换档重画（ADR-0199）：解析投影的单应只对「画那一刻的 posType」成立，换档必须重算。
check(
  "覆盖层跟着相机档位重画：进作战 / 开关商店都会重算单应（ADR-0199）",
  /async function redrawOverlay\(\)/.test(hudSrc) &&
    /watch\(cameraPosType, \(\) => void redrawOverlay\(\)\)/.test(hudSrc) &&
    /if \(cur === TEST_ROUTE_ID\) await showTestFor\(\)/.test(hudSrc) &&
    /else await showRouteFor\(cur\)/.test(hudSrc),
);
// 相机探针改独立线程（ADR-0082）：不与「抓到 `300` 才开」的内存扫描绑定 —— 单人局没有 `300`，
// 或者 HUD 在对局中途启动时，扫描压根不跑，探针也就永远不执行（用户 2026-12-04）。
// 现在由 `spawn_camera_probe` 每秒驱动一次，失败 15 s 后重试；开关商店时读
// `AutoChessCameraPlugin.m_positionType`（实机 `+0x3C`）判「商店开 / 关」。
check(
  "相机探针独立成线程，不依赖 `300` 触发的扫描（ADR-0081 / ADR-0082）",
  /pub fn spawn_camera_probe\(app: tauri::AppHandle\)/.test(memWatermark) &&
    /memrounds::spawn_camera_probe\(app\.handle\(\)\.clone\(\)\)/.test(read("src-tauri", "src", "lib.rs")) &&
    /fn maybe_probe_camera\(app: &tauri::AppHandle, h: w::Handle\)/.test(memWatermark) &&
    /static CAM_LAST_TRY_MS/.test(memWatermark) &&
    /冷却 \+ 退避/.test(memWatermark) &&
    !/maybe_probe_camera\(app, proc\.handle, 0\)/.test(memWatermark) &&
    !/maybe_probe_camera\(app, h, c\.scene_addr/.test(memWatermark),
);
// 第一回合的状态对象（ADR-0076）：`forceEndTs` 还没写（0）时也要收候选，
// 但只在与链上阶段头一致时采用；「链上有、服务端对象没扫到」这条路的选型要快。
check(
  "第一回合：`forceEndTs==0` 的状态对象也收，按链上阶段头收口（ADR-0076）",
  /\(0\.\.=110\)\.contains\(&state\) && ts_plausible\(ts\)/.test(memWatermark) &&
    !/ts != 0 && ts_plausible\(ts\)/.test(memWatermark) &&
    /matches_chain_loose/.test(memWatermark) &&
    /if st\.force_end == 0 && !matches_chain_loose\(&st\)/.test(memWatermark) &&
    /NO_SERVER_STATUS_TICKS/.test(memWatermark) &&
    /no_server_status_ticks >= NO_SERVER_STATUS_TICKS/.test(memWatermark),
);
// 状态对象孪生（ADR-0074）：同一回合的几份 `AutoChessBattleSceneStatus` 判据全打平时，
// 要按「谁带盟约载荷」挑；挑到全 0 的那份时丢掉重扫（每回合一次）。
check(
  "状态对象孪生：判据打平时按盟约载荷挑 + 全 0 时丢掉重扫（ADR-0074）",
  /fn status_bond_richness\(/.test(memWatermark) &&
    /status_bond_richness\(handle, va\) > status_bond_richness\(handle, \*bva\)/.test(memWatermark) &&
    /fn capture_prep_bonds\([\s\S]{0,400}?\) -> bool \{/.test(memWatermark) &&
    /rescan_asked/.test(memWatermark) &&
    /层数整张全 0/.test(memWatermark) &&
    /why\(&format!\("盟约层数整张全 0/.test(memWatermark),
);
// 悬赏候选不按 kind 过滤：R9 载荷里那张 `enemyeffect_5_1`（源石虫·特训，
// `kind = training`）**是游戏里真有的悬赏卡**（用户 2026-11-30 确认），照常画。
check(
  "悬赏候选不按 kind 过滤（R9 的「源石虫·特训」是游戏里真有的卡）",
  /bountyEntriesOf\(bounties\.value, run\.value\.bountyKeys\)/.test(hudSrc) &&
    !/bountyOfferTraining/.test(hudSrc),
);
// `[bounty-ui]` 诊断的 watch 源是**数组**，Vue 在 setup 阶段就会求一次初值 —— 那一下会
// 一路读到 `bountyWin → netBounty`。所以 `net` / `netBounty` 必须声明在悬赏 computed 之前；
// 挪到后面的「网络旁路」一节，七个窗口一启动就全挂 `Cannot access 'netBounty' before initialization`
// （2026-11-30 23:39 实机）。这条检查钉住声明顺序。
const netDeclAt = hudSrc.indexOf("const net = ref<NetState | null>(null)");
const netBountyAt = hudSrc.indexOf("const netBounty = computed(");
check(
  "net / netBounty 声明在悬赏 computed 之前（诊断 watch 会在 setup 期求初值）",
  netDeclAt > 0 &&
    netBountyAt > netDeclAt &&
    netBountyAt < hudSrc.indexOf("const bountyWin = computed("),
);
// 悬赏候选的寿命按**阶段**收（用户 2026-12-05，ADR-0087）：`2 特训备战` / `103` 重开里画，
// 翻到 `3 备战` 就收；读不到阶段、或内存回合与 `302.round` 对不上时退回回合判 ——
// 302 先到、poll 还停在上一回合的那一两拍，不能拿上一档的 `4 作战` 把新候选关掉。
check(
  "悬赏候选随选卡阶段收起（state 2/103 才画；回合对不上退回回合判，ADR-0087）",
  /const bountySelectPhase = computed<boolean \| null>/.test(hudSrc) &&
    /st\.state === 2 \|\| st\.state === 103/.test(hudSrc) &&
    /sel > 0 && st\.round !== sel/.test(hudSrc) &&
    /roundOpen && bountySelectPhase\.value !== false/.test(hudSrc) &&
    /\(bountyStateOpen && bountyPicks\.length\)/.test(hudSrc) &&
    /if \(!bountyOfferOpen\.value\) return `\$\{where\} · 悬赏档`;/.test(hudSrc),
);
// 悬赏选卡屏里不画「本回合出怪」（用户 2026-12-12）：R3 / R9 / R11 的 `2 特训备战` / `103`
// 期间出怪还没定（悬赏会额外加怪），块整块收起；选完进 `3 备战` 立刻恢复。
// 只认内存的 `round + state`，不跟 `302` 的回合对齐走 —— 抓包没到也要收。
check(
  "悬赏选卡屏不画「本回合出怪」（R3/9/11 的 state 2/103，ADR-0195）",
  /const bountyPicking = computed\(\(\) =>/.test(hudSrc) &&
    /bountyLastRound\(st\.round\) !== null && \(st\.state === 2 \|\| st\.state === 103\)/.test(
      hudSrc,
    ) &&
    /liveCardOn\('rounds'\) \|\| \(liveCardOn\('mobs'\) && !bountyPicking\)/.test(hudSrc) &&
    /liveCardOn\('mobs'\) && !bountyPicking/.test(hudSrc) &&
    /bountyPicking\.value\s*\?\s*\[\]/.test(hudSrc) &&
    /，选卡中/.test(hudSrc),
);
// 残余说明文案（ADR-0063 §5）：空态只留一句事实，原理句压成状态，实现细节（包号 / 实例号 /
// 内存字段）不上屏。这几句是上一轮漏掉的，回来一句就红。
check(
  "说明性文案：历史 / 路线 / 悬赏兜底只留状态，包号与内存细节不上屏（ADR-0063 §5）",
  !/打完一局（或确认中途退出）后会自动存一份/.test(histListSrc) &&
    !/先用网格看|认出本局战场后|池子里没有它的 spawn 行|算不出这只悬赏怪/.test(hudSrc) &&
    !/抓包 337|客户端条目里没有敌人名字|内存只能给敌人 id|内存里可能还在托管/.test(hudSrc) &&
    /还没有对局记录/.test(histListSrc) &&
    /这张场地未标定/.test(hudSrc) &&
    /本局战场未认出/.test(hudSrc),
);
// 说明文案再收一轮（用户 2026-12-05，ADR-0063 §6）：上一轮留下当「数据解释」的那几句也删了 ——
// 数值四维就在卡上，加成口径 / 本局生命来源 / 漏怪为什么带 + / 种子含义 / 路线悬赏说明都不再写；
// 自检面板那两条「为什么 / 怎么办」也去掉，只留提权 / Python / 抓包 / 热键 / 数据包的状态行。
const selfSrc = read("src", "components", "HudSelfCheck.vue");
check(
  "说明性文案（二）：详情卡口径 / 加成说明 / 漏怪与种子悬停 / 自检提示只留数据（ADR-0063 §6）",
  !/detailScaleText|scaleHint|class="detail-scale"|class="scale-note"/.test(hudSrc) &&
    !/封顶回合的明细未读到|没进联防的回合读不到|同一张图 \+ 同一个种子|首领只在回合 14 \/ 15 出场/.test(hudSrc) &&
    !/识别到新的一局/.test(hudSrc) &&
    !/\.hud-hint|function say\(/.test(hudSrc) &&
    !/\{\{ detail\.index \}\} · \{\{ detail\.id \}\}/.test(hudSrc) &&
    !/前台是全屏程序|仍能显示，但本局的开局常量会缺/.test(selfSrc),
);
// 详情卡的页签（用户 2026-12-05，ADR-0088）：`级别 N` = 图鉴原值（不乘卫戍的回合 / 模式加成）；
// 从当回合的敌人 / 首领卡进来时，末位多一个 `回合 N` 页签（加成后的四维）并默认停在这一页；
// 从图鉴进来不传 round，也就没有这一页。照 actool 的 `EnemySheet` 排，去掉「登场」与「敌人模型」。
const sheetSrc = read("src", "components", "EnemySheet.vue");
const sheetTpl = sheetSrc.slice(sheetSrc.indexOf("<template>"), sheetSrc.indexOf("<style"));
check(
  "敌人详情卡：级别页签 = 图鉴原值，末位「回合 N」= 当回合加成（图鉴入口不加，ADR-0088）",
  /<EnemySheet[\s\S]{0,400}:round="detailFrom === 'card' \? run\.round : null"/.test(hudSrc) &&
    /:scale="detailFrom === 'card' \? roundScale : null"/.test(hudSrc) &&
    /:blood="detailFrom === 'card' \? bossBloodOf\(detail\.id\) : null"/.test(hudSrc) &&
    !/detailRawOpen|原始数据/.test(hudSrc) &&
    /const showRound = computed\(\(\) => props\.round != null && props\.round > 0\)/.test(sheetSrc) &&
    /levelIndex = ref\(showRound\.value \? props\.enemy\.levels\.length : 0\)/.test(sheetSrc) &&
    /回合 \{\{ round \}\}/.test(sheetTpl) &&
    /<details[\s\S]{0,200}天赋/.test(sheetTpl) &&
    /<details[\s\S]{0,200}技能/.test(sheetTpl) &&
    !/<details[^>]*\sopen/.test(sheetTpl) &&
    /statRows/.test(sheetSrc) &&
    /最大生命值/.test(sheetSrc) &&
    /攻击力/.test(sheetSrc) &&
    /相关敌人/.test(sheetTpl) &&
    !/levelFacts/.test(sheetSrc) &&
    !/EnemyOrigin|EnemyModel/.test(sheetSrc) &&
    !/登场|敌人模型/.test(sheetTpl),
);
// 回合计数行：**本回合出怪类型那一格描金边**（用户 2026-12-02：「把当回合的出怪类型加个高亮边框」）。
// 四个计数的数字都是累计值，靠边框才看得出「这一回合在打哪一类」。**首领回合 14/15 也有类型**
// （波次 = Boss + Boss 特色单位 + 特训敌人，特训那批照样带类型），所以这条对 1–15 回合一视同仁。
// `autoMarks[当前回合]` 是唯一来源：读不到这一回合 / 整回合只认得出特异时才是 null（一格都不描）。
check(
  "回合计数：图标在左、名称右上、计数右下；本回合那一类用 inset 金边（不加尺寸）",
  /const nowType = computed<string \| null>\(\(\) =>[\s\S]{0,220}?bountyPicking\.value \? null : \(autoMarks\.value\[countRound\.value\] \?\? null\)/.test(
    hudSrc,
  ) &&
    /now: t\.type === nowType/.test(hudSrc) &&
    // 高亮用 inset 阴影而不是真边框：换回合只换颜色，整排数字不会跳
    /\.count-item\.now \{[\s\S]{0,200}?box-shadow: inset 0 0 0 1px/.test(hudSrc) &&
    /\.count-item \{[\s\S]{0,300}?border: 0;/.test(hudSrc) &&
    // 名称在上、计数在下（`.count-text` 竖排），数字 12.5/700
    /\.count-text \{[\s\S]{0,160}?flex-direction: column/.test(hudSrc) &&
    /\.count-num \{[\s\S]{0,160}?font-size: 12\.5px;/.test(hudSrc),
);
check(
  "每回合商店等级：Rust 按回合存 shopLv，前端透传；老存档缺这一格不画",
  /pub struct RecRound \{[\s\S]{0,900}pub shop_lv: i32/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /rounds: std::collections::BTreeMap<\(i32, i32\), RecRoundCell>/.test(
      read("src-tauri", "src", "memrounds.rs"),
    ) &&
    /shopLv: typeof r\.shopLv === "number"/.test(recKernel) &&
    /\{\{ r\.shopLv \?\? "—" \}\}/.test(hudSrc),
);
check(
  "卡头：最终血量/开局血量；标题行没有商店 / 开局血那一行",
  /\{\{ p\.hp \}\}\{\{ p\.bandHp \?/.test(hudSrc) &&
    /最终血量 \$\{p\.hp\} \/ 开局血量/.test(hudSrc) &&
    !/class="rec-meta"/.test(hudSrc) &&
    !/recBandTrail/.test(hudSrc),
);
check(
  "回合表模板：一行一回合（R / 盟约 / 商店 / 漏）+ 展开布阵与备战区 + 精锐干员金框",
  /class="ia-trow"/.test(hudSrc) &&
    /class="ia-texp"/.test(hudSrc) &&
    /备战区/.test(hudSrc) &&
    /elite: g\.op\.golden/.test(hudSrc) &&
    /\.ia-unit\.elite/.test(hudSrc),
);

check(
  "漏怪：两份来源都读（服务端 + 链上客户端），去重键不带回合、按 enemyInstId 整局只算一次",
  /escapes: std::collections::BTreeMap<\(i32, i32, bool, String\), i32>/.test(
    read("src-tauri", "src", "memrounds.rs"),
  ) &&
    /HelpBattleData\.escapedEnemyInfos/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /escapes\.extend\(ch\.escapes/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /\[leaks\] R\{\} P\{\}/.test(read("src-tauri", "src", "memrounds.rs")),
);

// 自战漏怪**明细**（用户 2026-12-01：「自战漏只有数量，没有明细，还不如之前」）：
// 采集端把 `337` 正文落到 `leaks.jsonl` → Rust 解出 `enemyInstId` → 用同一回合「应出」的
// `instIdList` 反查敌人 id → 记录本按 `inst` 去重、映射晚到也能补 → 前端逐只画。
check(
  "自战漏明细：`337` 正文 → enemyInstId → 应出映射反查敌人，逐只记、能补",
  /fn leaks_raw\(\) -> Vec<NetLeak>/.test(read("src-tauri", "src", "netsniff.rs")) &&
    /leaks\.jsonl/.test(read("src-tauri", "src", "netsniff.rs")) &&
    /fn parse_337\(hex: &str\)/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /fn pick_self_inst\(/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /fn resolve_self_escapes\(/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /fn note_self_escape\(/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /pub inst_enemy: BTreeMap<i32, String>/.test(read("src-tauri", "src", "memrounds.rs")) &&
    // 名字兜底三档：同回合流水 → 整场反查表（同实例不同敌人就不用）→ 应出映射
    /from_escapes\s*\.get\(\s*&\(\*round, esc\.inst, esc\.token\)\)/.test(
      read("src-tauri", "src", "memrounds.rs"),
    ) &&
    /fn pick_self_inst\(/.test(read("src-tauri", "src", "memrounds.rs")) &&
    // 实例号没有上限（召唤物是 32 位编码：`召唤者<<16 | 序号<<8 | 1`，实机 1310977）
    !/\*c <= 1_000_000/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /inst_enemy_seen: std::collections::BTreeMap<\(i32, bool\), String>/.test(
      read("src-tauri", "src", "memrounds.rs"),
    ) &&
    /inst_enemy_bad: std::collections::BTreeSet<\(i32, bool\)>/.test(
      read("src-tauri", "src", "memrounds.rs"),
    ) &&
    // 每回合一行「流水读到了几条」—— R8 整回合 0 条这类问题靠它定位
    /fn log_escape_diag\(/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /\[esc\] R\{round\} 流水/.test(read("src-tauri", "src", "memrounds.rs")) &&
    // 应出那份 `SelfBattleData.enemyInfos` 是 `ListDict<int uid, List<SelfEnemyInfo>>`
    // （不是 dump.cs 说的 List）：按 16 字节一条的键值读，4 位玩家的 inst 都进映射
    // **链上映射每拍都合并**（服务端那份会晚一拍；只信服务端 → 本回合漏的实例未识别）
    /out\.inst_enemy\.insert\(inst, enemy\)/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /if out\.enemies\.is_empty\(\) && !v\.is_empty\(\)/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /fn list_dict_pairs\(/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /fn self_enemy_lists_of\(/.test(read("src-tauri", "src", "memrounds.rs")) &&
    // 元素可能是「对象指针」（8 字节步长）也可能是「值类型内联」（16 字节步长）：两种都试
    /fn self_enemy_structs_of\(/.test(read("src-tauri", "src", "memrounds.rs")) &&
    // 元素已确认是 SelfEnemyInfo；这一版字段整组重排（inst@0x10 / action@0x14 / enemyId@0x18），
    // 所以排布要整组一起试，不能只挪 enemyId 偏移
    /const SELF_ENEMY_LAYOUTS: \[\(usize, usize, usize\); 3\]/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /fn self_enemy_info_slots_line\(/.test(read("src-tauri", "src", "memrounds.rs")) &&
    // 性能护栏（2026-12-01 20:0x 那局被解析拖到卡在 R3）：整表解析有缓存、诊断只做最便宜的几读
    /fn chain_parse_cache\(/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /fn chain_pick_cache\(/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /\[perf\] 悬赏\/应出 解析/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /bounty_enemies_of_chain\(h, sd, self_index\)/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /const list = s\.escapes \?\? \[\]/.test(read("src", "hudRecords.ts")) &&
    /另有 \{\{ e\.missing \}\} 只（未识别）/.test(hudSrc) &&
    /export interface RecSelfEscape/.test(read("src", "liveRounds.ts")),
);

// 漏怪显示合并（用户 2026-12-01：「同回合相同名称的敌人合并一下，简洁一点」；
// 2026-12-10 起自战漏与联防流水也合成一张表，ADR-0157）：
// 合并/补数口径由「记录视图·漏怪…」fixture 行为断言守；这里只留模板与展示不变量。
check(
  "漏怪模板：同回合同名一行 `×N`、「另有 N 只」与漏怪回合数都上屏",
  /class="rec-leak-n">×\{\{ e\.count \}\}/.test(hudSrc) &&
    /漏怪回合数: \{\{ p\.leakRounds \}\} · 漏 \{\{ p\.leakShown \}\}/.test(hudSrc) &&
    /\.rec-leak-n \{/.test(hudSrc),
);

// 自战漏与漏怪合并 + 每位玩家统一一行「漏怪回合数: N · 漏 M」（ADR-0157）
{
  const adr = read("docs/adr", "0157-merge-self-and-help-leaks.md");
  const hudSrc = read("src", "components", "HudApp.vue");
  check(
    "自战漏与漏怪合并成一段，每位玩家都有「漏怪回合数 · 漏」摘要（ADR-0157）",
    /漏怪回合数/.test(hudSrc) &&
      !/rec-leaks-h">自战漏/.test(hudSrc) &&
      /leakRounds/.test(adr),
  );
}

// 悬赏额外怪：漏怪行标「悬赏」而不是「召唤」（ADR-0158）
{
  const adr = read("docs/adr", "0158-leak-bounty-tag.md");
  const hudSrc = read("src", "components", "HudApp.vue");
  const rec = read("src", "hudRecords.ts");
  check(
    "漏怪里的悬赏额外怪标「悬赏」、不再标「召唤」（ADR-0158）",
    /bounty\?: boolean/.test(rec) &&
      /rec-bounty">悬赏/.test(hudSrc) &&
      /悬赏额外/.test(adr),
  );
}

// 每回合实际战斗时长（ADR-0159）
{
  const adr = read("docs/adr", "0159-round-battle-duration.md");
  const adr2 = read("docs/adr", "0160-battle-clock-dps.md");
  const memRs = read("src-tauri", "src", "memrounds.rs");
  const hudSrc = read("src", "components", "HudApp.vue");
  check(
    "每回合实际战斗时长读游戏时钟（m_realPlayTime）并算 DPS（ADR-0159 / 0160）",
    /fn absorb_phase\(/.test(memRs) &&
      /fn battle_clock_of\(/.test(memRs) &&
      /battle_seg/.test(memRs) &&
      /fn 回合战斗时长按战斗实例分段/.test(memRs) &&
      /battleSecs\?: number/.test(read("src", "liveRounds.ts")) &&
      /battleSecs:/.test(read("src", "hudRecords.ts")) &&
      // 战斗时长统一写「游戏时间 N秒」（ADR-0224）；battleText / DPS 口径在 hudOutput.ts
      /游戏时间 \{\{ battleText\(g\.battleSecs\) \}\}/.test(hudSrc) &&
      /游戏时钟|战斗时钟/.test(adr2),
  );
}

// 本局奖杯 = 按对局结束状态查表推断（ADR-0206）；赛季总奖杯差值那套旧读法已删
{
  const adr = read("docs/adr", "0206-trophy-inferred-from-settle.md");
  const histRs = read("src-tauri", "src", "history.rs");
  const settlementRs = read("src-tauri", "src", "settlement.rs");
  const memRs = read("src-tauri", "src", "memrounds.rs");
  const hudSrc = read("src", "components", "HudApp.vue");
  check(
    "本局奖杯按对局结束状态查表推断（ADR-0206 / 0214）",
    /pub\(crate\) fn trophy_from_settle/.test(settlementRs) &&
      /fn trophy_of_json/.test(settlementRs) &&
      /settlement::settle_of_json/.test(histRs) &&
      /settlement::trophy_of_json/.test(histRs) &&
      /fn fill_inferred_trophy/.test(histRs) &&
      /hideWin/.test(settlementRs) &&
      /trophy: self\.trophy,/.test(memRs) &&
      /pub trophy: Option<i32>/.test(memRs) &&
      /trophiesPerClear/.test(adr) &&
      /hiddenCore/.test(adr) &&
      /trophy\?: number/.test(read("src", "liveRounds.ts")) &&
      /const recTrophy = computed/.test(hudSrc) &&
      // 旧差值读法（ADR-0164 / 0173）已整个删掉：探针、快照、补写都不该再在
      !/fn read_trophy_map/.test(memRs) &&
      !/fn trophy_snapshot/.test(memRs) &&
      !/fn spawn_trophy_probe/.test(memRs) &&
      !/patch_saved_trophy/.test(memRs) &&
      !/trophy_base/.test(memRs) &&
      !/spawn_trophy_probe/.test(read("src-tauri", "src", "lib.rs")),
  );
}

// 奖杯显示成图标 + 数字，历史列表 / 详情头都带（ADR-0165）
{
  const adr = read("docs/adr", "0165-trophy-icon-display.md");
  const hudSrc = read("src", "components", "HudApp.vue");
  const histSrc = read("src", "components", "HistoryList.vue");
  const badge = read("src", "components", "TrophyBadge.vue");
  const summary = read("src-tauri", "src", "history.rs");
  check(
    "奖杯显示成图标 + 数字，历史列表与详情头共用（ADR-0165）",
    /<span class="trophy-ico"/.test(badge) &&
      /\.\.\/assets\/trophy\.png/.test(badge) &&
      /maskImage/.test(badge) &&
      /v-if="count > 0"/.test(badge) &&
      /<TrophyBadge v-if="recTrophy"/.test(hudSrc) &&
      /<TrophyBadge v-if="m\.trophy"/.test(histSrc) &&
      /pub trophy: Option<i32>/.test(summary) &&
      /settlement::trophy_of_json/.test(summary) &&
      /trophy\?: number \| null/.test(read("src", "matchHistory.ts")) &&
      exists("src", "assets", "trophy.png") &&
      !/rdh-res/.test(hudSrc) &&
      !/histResult/.test(hudSrc) &&
      /图标/.test(adr),
  );
}

// 奖杯差值 / 补写那套已删（ADR-0173 被 ADR-0206 取代）
{
  const adr = read("docs/adr", "0173-trophy-patch-after-settle.md");
  const memRs = read("src-tauri", "src", "memrounds.rs");
  check(
    "奖杯探针补写那套已删（ADR-0173 → ADR-0206）",
    /已被取代（2026-12-15）/.test(adr) &&
      !/TROPHY_AWARD_WINDOW_SECS/.test(memRs) &&
      !/fn note_trophy_award/.test(memRs) &&
      !/fn patch_saved_trophy/.test(memRs) &&
      !/补写奖杯只动那一格/.test(memRs),
  );
}

// 结算结果：R14/R15 过没过进对局记录（ADR-0174）
{
  const adr = read("docs/adr", "0174-settle-result-from-settle-data.md");
  const memRs = read("src-tauri", "src", "memrounds.rs");
  const summary = read("src-tauri", "src", "history.rs");
  const hist = read("src", "components", "HistoryList.vue");
  const hudSrc = read("src", "components", "HudApp.vue");
  const core = read("src", "matchHistory.ts");
  check(
    "结算结果（R14/R15 过没过）进对局记录（ADR-0174）",
    /fn read_settle_body\(/.test(memRs) &&
      /fn read_settle_result\(/.test(memRs) &&
      /fn settle_kind\(/.test(memRs) &&
      /"hideWin"/.test(memRs) &&
      /"earlyFail"/.test(memRs) &&
      /pub settle: Option<RecSettle>/.test(memRs) &&
      /settle: self\.settle\.clone\(\)/.test(memRs) &&
      // 结算窗只有 0.3 s：首领战那一拍用 100 ms 轻探盯 state
      /for _ in 0\.\.\(POLL_MS \/ 100\)/.test(memRs) &&
      /pub settle: Option<MatchSettleBrief>/.test(summary) &&
      /records\.settle/.test(adr) &&
      /export function settleTextOf\(/.test(core) &&
      /return `回合 \$\{n\} \$\{passed \? "通过" : "失败"\}`/.test(core) &&
      /settleTextOf\(m\.settle\)/.test(hist) &&
      /settleTextOf\(histSettle\.value\)/.test(hudSrc),
  );
}

// 悬赏卡 ① 的第二行换成攻击性（ADR-0175）
{
  const adr = read("docs/adr", "0175-bounty-card-attack-style.md");
  const hudSrc = read("src", "components", "HudApp.vue");
  check(
    "悬赏卡 ① 的第二行写攻击性，不再写「本回合额外」（ADR-0175）",
    /\{\{ attackStyleTextOf\(o\.enemyId\) \}\}/.test(hudSrc) &&
      !/class="st-meta">本回合额外/.test(hudSrc) &&
      /本回合因悬赏额外加的怪/.test(hudSrc) &&
      /attackStyleTextOf\(o\.enemyId\)/.test(adr),
  );
}

// 悬赏选卡屏不提前高亮回合类型；悬赏卡第二行统一写攻击性；小字改白（ADR-0222）
{
  const adr = read("docs/adr", "0222-bounty-pick-highlight-and-card-meta.md");
  const hudSrc = read("src", "components", "HudApp.vue");
  check(
    "悬赏选卡屏不高亮回合类型、候选与已选卡写攻击性、st-meta 改白（ADR-0222）",
    /const nowType = computed<string \| null>\(\(\) =>[\s\S]{0,220}?bountyPicking\.value \? null : \(autoMarks\.value\[countRound\.value\] \?\? null\)/.test(
      hudSrc,
    ) &&
      /class="st-meta">已选 · \{\{ attackStyleTextOf\(o\.entry\.enemyId\) \}\}/.test(hudSrc) &&
      /class="st-meta">\{\{ attackStyleTextOf\(o\.entry\.enemyId\) \}\}/.test(hudSrc) &&
      !/class="st-meta">\{\{ bountyRoundsText\(o\.entry\) \}\}/.test(hudSrc) &&
      /\.st-meta \{[\s\S]{0,120}?color: var\(--ak-text\);/.test(hudSrc) &&
      /bountyPicking/.test(adr),
  );
}

// 战斗时长统一「游戏时间 N秒」（ADR-0224）
{
  const adr = read("docs/adr", "0224-battle-duration-game-seconds.md");
  const hudSrc = read("src", "components", "HudApp.vue");
  const outSrc = read("src", "hudOutput.ts");
  check(
    "所有战斗时长统一写「游戏时间 N秒」（ADR-0224）",
    /return `\$\{Math\.floor\(secs\)\}秒`/.test(outSrc) &&
      !/battleSecsText/.test(hudSrc) &&
      !/战斗时长/.test(hudSrc) &&
      !/游戏战斗/.test(hudSrc) &&
      /游戏时间 \{\{ battleText\(g\.battleSecs\) \}\}/.test(hudSrc) &&
      /游戏时间 \$\{battleText\(recSecs\(r\)\)\}/.test(hudSrc) &&
      /游戏时间 <b>\{\{ battleText\(dmgTip\.row\.secs\) \}\}<\/b>/.test(hudSrc) &&
      /游戏时间 \$\{battleText\(secs\)\}/.test(outSrc) &&
      hudOutput.battleText(129.7) === "129秒" &&
      hudOutput.battleText(0) === "" &&
      /游戏时间 N秒/.test(adr),
  );
}

// 输出卡榜单下三行锚点下线：实况与记录都不画，数据留档（ADR-0223）
{
  const adr = read("docs/adr", "0223-remove-output-anchors-keep-data.md");
  const hudSrc = read("src", "components", "HudApp.vue");
  const outSrc = read("src", "hudOutput.ts");
  const roundsSrc = read("src", "liveRounds.ts");
  const mem = read("src-tauri", "src", "memrounds.rs");
  check(
    "榜单下三行锚点从实况与对局记录下线，数据仍落盘（ADR-0223）",
    // 实况与记录模板都不再画这三行（旧 class / 文案一并删）
    !/class="bd-note"/.test(hudSrc) &&
      !/class="rec-boss-note"/.test(hudSrc) &&
      !/领袖血条 · 已打/.test(hudSrc) &&
      !/上行 · 我方对领袖/.test(hudSrc) &&
      !/服务端 · 我方对领袖/.test(hudSrc) &&
      !/hpDonePct/.test(outSrc) &&
      !/serverMine/.test(outSrc) &&
      /class="rec-boss"/.test(hudSrc) &&
      // 前端类型
      /bossServerDamage\?: RecBossServerDamage\[\]/.test(roundsSrc) &&
      /ratio\?: number/.test(roundsSrc) &&
      // Rust 落盘两格
      /pub boss_server_damage: Vec<RecBossServerDamage>/.test(mem) &&
      /pub struct RecBossServerDamage/.test(mem) &&
      /pub ratio: Option<f32>/.test(mem) &&
      /fn absorb_boss_server/.test(mem) &&
      /hp_ratio: std::collections::BTreeMap<i32, f32>/.test(mem) &&
      /Records\.bossServerDamage/.test(adr) &&
      /Records\.bossHp\[\]\.ratio/.test(adr),
  );
}

// 榜单前三并进「输出」卡，两截共用一个 总伤害/DPS 切换（ADR-0176）
{
  const adr = read("docs/adr", "0176-output-card-single-toggle.md");
  const hudSrc = read("src", "components", "HudApp.vue");
  const sections = read("src", "hudSections.ts");
  check(
    "榜单前三并进「输出」卡，两截共用一个 总伤害/DPS 切换（ADR-0176）",
    /liveCardOn\('output'\)[\s\S]{0,140}bossDmgRows\.length \|\| \(liveOutputRows\.length && !inHelpBattle\)/.test(
        hudSrc,
      ) &&
      // 一张卡里两截：上半「对领袖 · 榜单前三」、下半「我方 N 名」
      /class="bd-sub">对领袖 · 榜单前三</.test(hudSrc) &&
      /我方 \{\{ liveOutputRows\.length \}\} 名/.test(hudSrc) &&
      /\.bd-sub \{/.test(hudSrc) &&
      !/hud-bossdmg/.test(hudSrc) &&
      !/"bossdmg"/.test(sections) &&
      /一张卡、一个切换按钮/.test(hudSrc) &&
      /合成\*\*一张\*\*/.test(adr),
  );
}

// 空 HudRun 不许落盘（ADR-0178）：两个窗口互相清场
{
  const adr = read("docs/adr", "0178-empty-hudrun-not-persisted.md");
  const hudSrc = read("src", "components", "HudApp.vue");
  check(
    "空 HudRun 不落盘：跟随回合 / 悬赏档收尾两条只在有本局身份时 persist（ADR-0178）",
    /function runHasIdentity\(\): boolean \{/.test(hudSrc) &&
      /if \(!runHasIdentity\(\)\) \{\s*\n\s*run\.value = \{ \.\.\.run\.value, round: r \};/.test(hudSrc) &&
      /if \(!runHasIdentity\(\)\) \{\s*\n\s*run\.value = \{ \.\.\.run\.value, bountyKeys: \[\] \};/.test(
        hudSrc,
      ) &&
      /persist\("清场-endedAt"\)/.test(hudSrc) &&
      /persist\("清场-endedSeq"\)/.test(hudSrc) &&
      /\[net\] \$\{GROUP\} scene/.test(hudSrc) &&
      /空本不许落盘/.test(hudSrc) &&
      /runHasIdentity/.test(adr),
  );
}

// 输出卡的两档切换挪进块头，游戏时长不上屏（ADR-0179）
{
  const adr = read("docs/adr", "0179-output-toggle-in-header.md");
  const hudSrc = read("src", "components", "HudApp.vue");
  check(
    "输出卡的两档切换在块头，正文不再占一行、不显示游戏时长（ADR-0179）",
    !/class="bd-metric"/.test(hudSrc) &&
      !/bd-metric-opt|bd-metric-dur|bd-metric \{/.test(hudSrc) &&
      /<div class="st-bh" :class="\{ shut: shut\('output'\) \}"/.test(hudSrc) &&
      /st-seg-btn[\s\S]{0,200}liveMetric = 'dps'/.test(hudSrc) &&
      !/战斗 \{\{ battleText\(liveBattleSecs\) \}\}/.test(hudSrc) &&
      /挪到\*\*块头右端\*\*/.test(adr),
  );
}

// 结算结论改成「回合 N 通过 / 失败」，详情里放到奖杯左边（ADR-0180）
{
  const adr = read("docs/adr", "0180-settle-text-and-position.md");
  const core = read("src", "matchHistory.ts");
  const hudSrc = read("src", "components", "HudApp.vue");
  check(
    "结算结论写「回合 N 通过 / 失败」，详情头放到奖杯左边（ADR-0180）",
    /return `回合 \$\{n\} \$\{passed \? "通过" : "失败"\}`/.test(core) &&
      !/R14 通过 \/ R15 通关/.test(core) &&
      /class="rdh-when">\{\{ histStamp \}\}<\/span>[\s\S]{0,700}class="rdh-settle"[\s\S]{0,900}<TrophyBadge v-if="recTrophy"/.test(
        hudSrc,
      ) &&
      /回合 N/.test(adr),
  );
}

// 详情头不再写结束时刻（ADR-0181）
{
  const adr = read("docs/adr", "0181-detail-head-no-end-clock.md");
  const hudSrc = read("src", "components", "HudApp.vue");
  check(
    "详情头只留开始时刻，结束时刻与 rdh-end 一起删掉（ADR-0181）",
    !/histEndClock/.test(hudSrc) &&
      !/class="rdh-end"/.test(hudSrc) &&
      !/^\.rdh-end \{/m.test(hudSrc) &&
      /class="rdh-when">\{\{ histStamp \}\}</.test(hudSrc) &&
      /结束时刻/.test(adr),
  );
}

// 记录页只留历史（ADR-0177）
{
  const adr = read("docs/adr", "0177-records-history-only.md");
  const hudSrc = read("src", "components", "HudApp.vue");
  check(
    "记录页只留「对局历史」，本局视图与入口全部删除（ADR-0177）",
    /const recView = ref<"list" \| "detail">\("list"\)/.test(hudSrc) &&
      !/recView === 'live'/.test(hudSrc) &&
      !/lobbyRows|rec-lobby/.test(hudSrc) &&
      !/rec-hist-entry/.test(hudSrc) &&
      !/backToLive/.test(hudSrc) &&
      /class="section-title">对局历史</.test(hudSrc) &&
      /ADR-0177/.test(hudSrc) &&
      /只留历史/.test(adr),
  );
}

// DPS 分母改用游戏内钟（ADR-0163）：`s_fixedPlayTime`，不是 `m_realPlayTime`（真实秒）
{
  const adr = read("docs/adr", "0163-dps-game-clock.md");
  const memRs = read("src-tauri", "src", "memrounds.rs");
  const hudSrc = read("src", "components", "HudApp.vue");
  check(
    "DPS 分母改用游戏内钟 s_fixedPlayTime（ADR-0163）",
    /game_secs: Option<f32>/.test(memRs) &&
      /fn battle_game_secs\(/.test(memRs) &&
      /fn 同一战斗实例跨回合按钟回落切段/.test(memRs) &&
      /fn 同一回合钟回落丢掉备战段/.test(memRs) &&
      /gameSecs\?: number/.test(read("src", "liveRounds.ts")) &&
      /gameSecs\?: number/.test(read("src", "hudRecords.ts")) &&
      /gameSecs:/.test(read("src", "hudRecords.ts")) &&
      // `recSecs` / `liveBattleSecs` 优先游戏钟的口径在 hudOutput.ts，由行为断言守着
      /gameSecs/.test(adr) &&
      /0163-dps-game-clock\.md/.test(read("docs/adr", "0160-battle-clock-dps.md")),
  );
}

// 首领输出改成「总伤害 / DPS」两档切换（ADR-0161）
{
  const adr = read("docs/adr", "0161-boss-damage-dps-toggle.md");
  const hudSrc = read("src", "components", "HudApp.vue");
  check(
    "首领输出区两档切换：总伤害 / DPS，DPS 用游戏时钟，缺时长显示「—」（ADR-0161）",
    /const bossMetric = ref<"damage" \| "dps">/.test(hudSrc) &&
      /总伤害/.test(hudSrc) &&
      /bossMetric === "dps"/.test(hudSrc) &&
      /c\.dps/.test(hudSrc) &&
      /it\.dps/.test(hudSrc) &&
      /rec-boss-switch/.test(hudSrc) &&
      /const liveMetric = ref<"damage" \| "dps">/.test(hudSrc) &&
      // 实况窗这组按钮 2026-12-12 挪进块头（ADR-0179），用的是块头那套 `st-seg-btn`
      /st-seg-btn/.test(hudSrc) &&
      /r\.dps/.test(hudSrc) &&
      /DPS/.test(adr),
  );
}

// 历史首领段头写总秒数，两档切换并入段头（ADR-0166）
{
  const adr = read("docs/adr", "0166-boss-header-seconds.md");
  const hudSrc = read("src", "components", "HudApp.vue");
  check(
    "历史首领段头写总秒数，总伤害 / DPS 切换并入段头（ADR-0166；时长写法改「游戏时间 N秒」，ADR-0224）",
    /游戏时间 \{\{ battleText\(g\.battleSecs\) \}\}/.test(hudSrc) &&
      /class="rec-boss-h-text"/.test(hudSrc) &&
      /v-if="g === bossRoundViews\[0\]"/.test(hudSrc) &&
      /single: bossRoundViews\.length === 1/.test(hudSrc) &&
      /总秒数/.test(adr),
  );
}

// 漏怪数按掉血补足（用户 2026-12-01）：漏一只扣 1 血、每回合封顶 10；封顶那几回合超过 10 只的
// 明细拿不到 —— 数量按掉血补上，封顶的数写成 `N+`（下界）。例：P1 流水 4 只 + R12 掉 10 血 → `14+`。
check(
  "漏怪数按掉血补足（封顶 10 血 → 显示 `N+`）",
  /export function leakCountOf\(/.test(read("src", "hudRecords.ts")) &&
    /if \(lost >= 10 && rec <= lost\) top = true/.test(read("src", "hudRecords.ts")) &&
    /leakShown: leakCount\.shown/.test(read("src", "hudRecords.ts")) &&
    /leakTop: leakCount\.top/.test(read("src", "hudRecords.ts")) &&
    /views\.reduce\(\(n, v\) => n \+ v\.leakShown, 0\)/.test(read("src", "hudRecords.ts")) &&
    /漏 \{\{ p\.leakShown \}\}\{\{ p\.leakTop \? '\+' : '' \}\}/.test(hudSrc),
);

// 每回合掉血（用户 2026-12-01：「第 7 回合全员掉血，但没有漏怪明细」）：以服务端那份
// 按人按回合的表 `status+0x68`（`[uid, cost]`）为准；没有才退回生命首末相减。
check(
  "每回合全员掉血：生命首末相减，回合表漏格写 `漏(-掉血)`（ADR-0218）",
  /hp_lost: match \(\*hp_start, \*hp_end\)/.test(read("src-tauri", "src", "memrounds.rs")) &&
    !/fn read_hp_cost\(/.test(read("src-tauri", "src", "memrounds.rs")) &&
    !/fn note_hp_cost\(/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /pub hp_lost: Option<i32>/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /pub hp_start: Option<i32>/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /pub hp_end: Option<i32>/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /hpLost:/.test(recKernel) &&
    /r\.hpStart - r\.hpEnd/.test(recKernel) &&
    /leakCellText\(recLeakOfRound\(p, r\.round\), r\.hpLost\)/.test(hudSrc) &&
    /:class="\{ lost: recLeakOfRound\(p, r\.round\) > 0 \|\| r\.hpLost \}"/.test(hudSrc) &&
    !/hpEnd !== r\.hpStart/.test(hudSrc) &&
    /hpLost\?: number/.test(read("src", "liveRounds.ts")),
);

// 记录表「兜」列（ADR-0218）：实际兜(参与兜)；参与兜 = 这一场联防的漏怪池 − 联防再漏，
// 记给这一回合所有没漏的玩家（含没被选进联防的那位）；漏了的玩家不给。
{
  const mem = read("src-tauri", "src", "memrounds.rs");
  const live = read("src", "liveRounds.ts");
  check(
    "记录表「兜」列：实际兜(参与兜)；参与兜 = 联防漏怪池 − 联防再漏，记给所有没漏的人（ADR-0218）",
    /<th class="c-n wide"[^>]*>兜<\/th>/.test(hudSrc) &&
      /coverCellText\(r\.cover\)/.test(hudSrc) &&
      /helpBattles\?: RecHelpBattle\[\]/.test(live) &&
      /export interface RecHelpBattle/.test(live) &&
      /pub help_battles: Vec<RecHelpBattle>/.test(mem) &&
      mem.includes("b.absorb_help(h, center, st.round, st.state)") &&
      mem.includes("ev.id != 369") &&
      recKernel.includes("r.cover = { actual: hit?.count ?? 0, part }") &&
      recKernel.includes("if ((leaks?.get(r.round) ?? 0) > 0) continue;") &&
      recKernel.includes("const part = Math.max(0, pool - (hb.escaped ?? 0))"),
  );
}

// 漏怪里的**召唤物**（用户 2026-12-01：「漏怪中的召唤物没有统计」）：客户端条目没有敌人名字、
// 归属也认不出（`0x18` 不是 `enemy_*` 字符串），以前 `read_str` 失败就丢；现在按 `337` 的
// 实例集合补归属。`337` 正文同时钉死是 `[u32 BE inst][u8 isToken]`（召唤物 inst ≥ 65536）。
check(
  "漏怪里的召唤物：没有敌人名字也收、按自己 337 的实例补归属；337 正文按 u32 解",
  /inst_candidates\.push\(i32::from_be_bytes\(\[bytes\[0\], bytes\[1\], bytes\[2\], bytes\[3\]\]\)\)/.test(
    read("src-tauri", "src", "memrounds.rs"),
  ) &&
    /if named\.is_empty\(\)/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /self_escape_insts/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /召唤物（未识别）/.test(hudSrc) &&
    /e\.enemy \? e\.name : e\.token/.test(hudSrc),
);

// 掉线标记（用户 2026-12-01：「第 9 回合 P2 退了，P4 是一开始就退了」）：`connectStateType`
// 翻转时记「第一次离线那一回合」，卡上标 `R9 离线` / `离线`；重连清掉。
check(
  "掉线标记：connectStateType=1 才算在线；原始值写日志；掉线后不再写新回合",
  /pub connect: Option<bool>/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /pub connect_raw: i32/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /frozen = round > first_off/.test(read("src-tauri", "src", "memrounds.rs")) &&
    // `connectStateType` 某一拍没读到（None）时，**已经判过离线的人**也要继续冻结 ——
    // 否则会给退了的人写出一条空的新回合行（2026-12-01 23:37 那局 P2 开局退、却多出 R15 空行）
    /if let Some\(first_off\) = self\.offline_since\.get\(&b\.index\)/.test(
      read("src-tauri", "src", "memrounds.rs"),
    ) &&
    /\[records\] connect @R\{r\}/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /fn runtime_player_status\(h: w::Handle, va: usize\) -> Option<\(i32, i32, i32, bool, i32, i32\)>/.test(
      read("src-tauri", "src", "memrounds.rs"),
    ) &&
    /pub offline_at: Option<i32>/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /class="rec-offline"/.test(hudSrc) &&
    /offlineAt\?: number/.test(read("src", "liveRounds.ts")),
);

check(
  "盟约那一格画的是「层数」（服务端 stackCnt）：人数只进悬停，没读到写 `?` 不拿人数冒充",
  /\$\{b\.layer\} 层/.test(hudSrc) &&
    /在场 \$\{b\.stack\} 人/.test(hudSrc) &&
    /rec-bond-na/.test(hudSrc) &&
    !/\$\{b\.stack\} 层/.test(hudSrc),
);
// **激活 = 人数达到 `activeCount`**：客户端 `0x1C`（`chars`）才是游戏算的达标布尔。
// 用户 2026-12-02 报「R2 聚合没达标却金色」——原因是当时拿客户端 `0x20` 当激活
// （2330 条里 602 条和人数达标不符），现在 `bondView` 用 `chars > 0` 推 `active`。
check(
  "盟约激活 = 人数达标：模板按 unmet 压暗，不再拿客户端 0x20 布尔（行为见记录视图断言）",
  /unmet: !b\.active/.test(hudSrc) &&
    /\.rec-bond\.unmet b \{/.test(hudSrc) &&
    /人数未达标，未激活/.test(hudSrc),
);
check(
  "盟约画所有有成员的（不是只画 active），一张都没有才画 `—`",
  /v-for="b in r\.bonds"/.test(hudSrc) &&
    !/r\.bonds\.filter\(\(x\) => x\.active\)/.test(hudSrc) &&
    /!r\.bonds\.length/.test(hudSrc),
);
// 用户 2026-12-06：「不，激活的始终在未激活的前，然后再层数降序」——
// 两段内部按层数降序；每个回合行和「现在」那一拍都走同一个 `bondViewsOf`，别只在模板里排。
check(
  "盟约排列：回合行与「现在」共用 bondViewsOf 这一处（排序行为见记录视图断言）",
  /function bondViewsOf\(/.test(recKernel) &&
    /bonds: bondViewsOf\(r\.bonds, look, layersByRound\.get\(r\.round\), all\)/.test(recKernel) &&
    /bonds: bondViewsOf\(p\.bonds, look, layersByRound\.get\(nowRound\), nowChess\)/.test(recKernel),
);
// 用户 2026-12-06：「盟约激活，没激活区分不够明显」—— 不再只差一档灰：未激活整条压暗到 40%，
// 激活用正文白 + 强调色层数。
check(
  "盟约激活 / 未激活一眼能分：激活=正文白 + 强调色层数，未激活整条 opacity 0.4",
  /\.ia-bond \{[^}]*color: var\(--ia-text\);/.test(hudSrc) &&
    /\.ia-bond b \{[^}]*color: var\(--ia-accent\);/.test(hudSrc) &&
    /\.ia-bond\.unmet \{[^}]*opacity: 0\.4;/.test(hudSrc) &&
    /\.ia-bond\.unmet b \{[^}]*color: var\(--ia-text-3\);/.test(hudSrc),
);
// 用户 2026-12-02：「R2 根本没有独行干员，怎么激活了」—— 独行只要 1 人，卡片上只有一个数字，
// 悬停里补「谁撑起来的」（`CharChess.bondIds`）。数据没加载到就只写人数，不编名字。
check(
  "盟约悬停把成员名拼到卡上、两处都传了棋子的 bondIds（行为见记录视图断言）",
  /b\.members\.join\('、'\)/.test(hudSrc) &&
    /bondsOfChess: \(id: string\) => bondsByChess\.get\(id\) \?\? \[\]/.test(hudSrc),
);
// 用户 2026-12-11：「盟约图标悬停显示其具体效果，要带具体数值的版本。信息窗和实况窗的都这么改。」
// 数据表里同一条效果两条文本：`desc` 是「一定比例」的占位版，`effectDesc` 才有数值 ——
// 悬停一律取后者（ADR-0167）。三处画盟约图标的地方共用 `bondEffectOf` / `bondTipOf` / `recBondTip`。
{
  const kit = read("packages", "sph-kit", "src", "bondModel.ts");
  const adr = read("docs/adr", "0167-bond-effect-hover.md");
  const bondsFile = dataJson("data", "autochess_bonds.json");
  const list = bondsFile?.bonds ?? [];
  // 只用正则去标签、不碰条件段（`<在场6名…>` 这类本身就是要显示的正文）
  const TAG = /<\/>|<\$[^>]*>|<@[^>]*>/g;
  const cleaned = list.map((b) => (b.effectDesc || b.desc || "").replace(/\\n/g, "\n").replace(TAG, ""));
  // 行为断言直接跑**同一份 TS 内核**（Node 22.18+ 能 import `.ts`；更老的 Node 只跳过这一半，
  // 源码断言照跑 —— 不让验证脚本自己变成「只能在某个机器上过」的东西）。
  let kernel = null;
  try {
    kernel = await import(new URL("../packages/sph-kit/src/bondModel.ts", import.meta.url).href);
  } catch {
    console.log("  （跳过 ADR-0167 的行为断言：当前 Node 不能直接 import .ts）");
  }
  check(
    "盟约悬停取 `effectDesc`（带数值那版）、只去渲染标签、保留条件段（ADR-0167）",
    /export function bondEffectText\(/.test(kit) &&
      kit.includes("bond.effectDesc || bond.desc") &&
      kit.includes('replace(/\\\\n/g, "\\n")') &&
      kit.includes("<\\/>|<\\$[^>]*>|<@[^>]*>") &&
      hudSrc.includes("bondEffectText, bondGroupOf, bondsInDisplayOrder") &&
      (!bondsFile || list.length >= 26) &&
      (!bondsFile || list.every((b) => typeof b.effectDesc === "string" && b.effectDesc.length > 0 && /\d/.test(b.effectDesc))) &&
      (!bondsFile || list.filter((b) => b.effectDesc !== b.desc).length >= 20) &&
      (!bondsFile || cleaned.filter((t) => /<在场|<达到|<每叠加|<首次到达/.test(t)).length >= 10) &&
      adr.includes("effectDesc") &&
      adr.includes("ADR-0167"),
  );
  // 「受层数影响」要换成**具体怎么受层数影响**（用户 2026-12-11：「不要引入具体层数」）：
  // 原地写成「（每层 +0.9%）」，不写死层数。行为断言直接跑同一份 TS 内核 + 真实数据。
  check(
    "盟约悬停把「受层数影响」换成「每层 +X」：不写死层数、标注数=随层参数数（ADR-0167）",
    /function annotatePerLayer\(/.test(kit) &&
      /function formatStep\(/.test(kit) &&
      /function findStandalone\(/.test(kit) &&
      kit.includes('const PER_LAYER_HINT = "受层数影响"') &&
      kit.includes("UNITS_AFTER_NUMBER") &&
      /export function bondEffectText\(bond: Bond\): string/.test(kit) &&
      !/bondEffectText\(bond: Bond, layers/.test(kit) &&
      !/myBondLayers/.test(hudSrc) &&
      (!kernel ||
        !bondsFile ||
        (list.every((b) => !kernel.bondEffectText(b).includes("受层数影响")) &&
          list.every((b) => {
            const scaling = (b.descParamBaseList ?? []).filter(
              (n, i) => (b.perStackParams?.[(b.descParamPerStackList ?? [])[i]] ?? 0) !== 0,
            ).length;
            return (kernel.bondEffectText(b).match(/每层/g) ?? []).length === scaling;
          }) &&
          kernel.bondEffectText(list.find((b) => b.bondId === "yanShip")).includes("（每层 +0.9%）") &&
          kernel.bondEffectText(list.find((b) => b.bondId === "docShip")).includes("（每层 +0.12%）") &&
          kernel
            .bondEffectText(list.find((b) => b.bondId === "siracusaShip"))
            .includes("攻击速度+25（每层 +0.8），持续32秒（每层 +0.4秒）") &&
          kernel
            .bondEffectText(list.find((b) => b.bondId === "kazimierzShip"))
            .includes("（至多+50%，每层 +1%）"))),
  );
  check(
    "盟约图标悬停三处：实况窗盟约块 / 历史详情盟约盘 / 回合表盟约格（ADR-0167）",
    /const bondById = computed/.test(hudSrc) &&
      /function bondEffectOf\(id: string\): string/.test(hudSrc) &&
      /function bondTipOf\(id: string, name: string, state\?: "banned" \| "usable"\): string/.test(hudSrc) &&
      /function recBondTip\(b: RecBondView\): string/.test(hudSrc) &&
      hudSrc.includes(":title=\"bondTipOf(b.bondId, b.name, bondShow === 'banned' ? 'banned' : undefined)\"") &&
      hudSrc.includes(":title=\"bondTipOf(b.id, b.name, b.banned ? 'banned' : 'usable')\"") &&
      hudSrc.includes(':title="recBondTip(b)"') &&
      /type RecBondView,/.test(hudSrc) &&
      adr.includes("ADR-0167"),
  );
}

// ── 5. 单实例 + 热键 + 自检 ──
check(
  "main.rs 进 Tauri 之前先 boot_plan（已有实例就唤醒并退出）",
  /if stronghold_hud_lib::boot_plan\(\) \{\s*\n\s*return;/.test(read("src-tauri", "src", "main.rs")),
);
check(
  "在跑的实例写心跳、轮询唤醒、退出清心跳",
  /instance::write_heartbeat\(&paths, me\)/.test(libSrc) &&
    /instance::take_wake\(&paths, instance::MODE\)/.test(libSrc) &&
    /instance::clear_heartbeat\(&paths\)/.test(libSrc),
);
check(
  "显示 / 隐藏那个全局热键用 RegisterHotKey 注册；注册失败定时重试（ADR-0144 起可重绑）",
  /RegisterHotKey\(std::ptr::null_mut\(\), HOTKEY_TOGGLE_ID/.test(hudRs) &&
    !/HOTKEY_LOCK_ID/.test(hudRs) &&
    // 重试改走 `WM_TIMER`：重试期间消息循环照常转（能收到重绑的线程消息）
    /SetTimer\(std::ptr::null_mut\(\), HOTKEY_RETRY_TIMER, 2000, None\)/.test(hudRs) &&
    /unsafe fn retry_missing\(/.test(hudRs) &&
    /WM_TIMER/.test(hudRs) &&
    /重试成功/.test(hudRs),
);
check(
  "自检覆盖抓包 / 热键 / 数据包（不写解释性提示，ADR-0063 §6）",
  ["被占用：", "manifest.json"].every((s) =>
    read("src", "components", "HudSelfCheck.vue").includes(s),
  ) &&
    // 穿透那套删了，热键只剩**信息窗**的显示 / 隐藏一条（ADR-0099），另加托盘 / 窗口 / 前台三行
    /Ctrl\+Alt\+H 信息窗 显示\/隐藏（全局）/.test(read("src", "components", "HudSelfCheck.vue")) &&
    /托盘/.test(read("src", "components", "HudSelfCheck.vue")) &&
    /实况窗 \{\{ liveRow \}\}/.test(read("src", "components", "HudSelfCheck.vue")) &&
    !/Ctrl\+Alt\+L/.test(read("src", "components", "HudSelfCheck.vue")) &&
    // 「独占全屏」不再一律禁：现在它是**前台那一行的状态**（ADR-0191 §4）；
    // 仍禁掉旧的指导口径（「仍能显示」这类解释性提示）
    !/仍能显示/.test(read("src", "components", "HudSelfCheck.vue")) &&
    /游戏（独占全屏）/.test(read("src", "components", "HudSelfCheck.vue")),
);
check(
  "自检能说「入站包被拦」：上行有、下行恒 0（ADR-0171）",
  /netInboundBlocked/.test(read("src", "api.ts")) &&
    /netInboundBlocked/.test(read("src", "components", "HudSelfCheck.vue")) &&
    /入站包被拦/.test(read("src", "components", "HudSelfCheck.vue")) &&
    /netInboundBlocked/.test(libSrc) &&
    /pub fn inbound_blocked/.test(read("src-tauri", "src", "netsniff.rs")) &&
    /s\.up > 50 && s\.down == 0/.test(read("src-tauri", "src", "netsniff.rs")),
);
check(
  "网络采集只剩进程内一份：net_capture.py 已下线、自检不再有 Python 行（ADR-0171）",
  !fs.existsSync(join(ROOT, "src-tauri", "assets", "net_capture.py")) &&
    !/CAPTURE_PY|start_python|python_version/.test(
      read("src-tauri", "src", "netsniff.rs") + libSrc,
    ) &&
    !/netSrc|python: string/.test(read("src", "api.ts")) &&
    !/pyFallback|pythonOk/.test(read("src", "components", "HudSelfCheck.vue")),
);
check(
  "提权改成「启动即要管理员」（ADR-0182）：清单 requireAdministrator 且被 build.rs 显式接上，启动闸在 main.rs",
  // 之前 `tauri_build::build()` 用的是 tauri-build 自带的 asInvoker 清单，仓里这份是死文件 ——
  // 所以这条同时钉「清单内容」与「清单接线」两件事，缺一条就退回「静默半残」。
  /level="requireAdministrator"/.test(read("src-tauri", "app-manifest.xml")) &&
    /WindowsAttributes::new\(\)\.app_manifest\(include_str!\("app-manifest\.xml"\)\)/.test(
      read("src-tauri", "build.rs"),
    ) &&
    /tauri_build::try_build\(attributes\)/.test(read("src-tauri", "build.rs")) &&
    /require_admin_or_exit\(\)/.test(read("src-tauri", "src", "main.rs")) &&
    // 闸在最前：连单实例判定都不该由非提权进程做
    read("src-tauri", "src", "main.rs").indexOf("require_admin_or_exit()") <
      read("src-tauri", "src", "main.rs").indexOf("boot_plan()") &&
    /pub fn require_admin_or_exit\(\)/.test(libSrc) &&
    /std::process::exit\(1\)/.test(libSrc),
);
// 清单必须是纯 ASCII（ADR-0182 §2）：tauri-winres 用 RC 字符串资源装它，非 ASCII 会被转成系统
// ANSI 代码页（936）的字节，Windows 按 UTF-8 解就报「并行配置不正确」，连 UAC 都弹不出来。
const manifestBytes = fs.readFileSync(join(ROOT, "src-tauri", "app-manifest.xml"));
check(
  "应用清单是纯 ASCII 且不带 <?xml ?> 声明（ADR-0182 §2）",
  manifestBytes.every((b) => b < 0x80) && !manifestBytes.toString("utf8").includes("<?xml"),
  [...manifestBytes].filter((b) => b >= 0x80).length + " 个非 ASCII 字节",
);
const winRs = read("src-tauri", "src", "win.rs");
const selfCheckVue = read("src", "components", "HudSelfCheck.vue");
check(
  "静默提权 / 「以管理员重启」整套删干净（ADR-0182 取代 ADR-0010 §2 的提权支路）",
  !/schtasks|TASK_NAME|ShellExecuteW|relaunch_elevated|run_elevated|create_task_elevated/.test(winRs) &&
    !/setup_silent_elevation|silent_elevation|restart_as_admin|relaunch_elevated/.test(libSrc) &&
    !/restartAsAdmin|setupSilentElevation/.test(read("src", "api.ts") + selfCheckVue) &&
    // 自检面板上不再有「未提权」这一档（能看见面板的进程一定已提权）
    !/check\??\.(value\.)?elevated/.test(selfCheckVue) &&
    // 计划任务那份 XML 模板（从面板抄来、带 ArknightsGarrison 字样）也不该留在仓里
    !/ArknightsGarrison silent elevation/.test(winRs) &&
    // 提权不再进自检 / 命令面（ADR-0063：一栏永远写「已提权」只是噪音）
    !/"elevated":/.test(libSrc) &&
    !/elevated: boolean/.test(read("src", "api.ts")),
);
check(
  "安装器 perMachine + 卸载钩子删防火墙规则（ADR-0182 §4）",
  conf.bundle?.windows?.nsis?.installMode === "perMachine" &&
    conf.bundle?.windows?.nsis?.installerHooks === "installer-hooks.nsh" &&
    /NSIS_HOOK_POSTUNINSTALL/.test(read("src-tauri", "installer-hooks.nsh")) &&
    /netsh\.exe" advfirewall firewall delete rule name="StrongholdHUD-NetTap"/.test(
      read("src-tauri", "installer-hooks.nsh"),
    ) &&
    // 规则名只在 netsniff.rs 一处定义，钩子里的名字必须和它一致
    read("src-tauri", "src", "netsniff.rs").includes('const FW_RULE: &str = "StrongholdHUD-NetTap";'),
);
// `netsh` 的 `program=` 参数**不能带内嵌引号**：argv 里带空格本来就没问题，加了字面引号 netsh 会
// 报「The application contains invalid characters」→ 规则加不上 → 入站包静默丢弃（ADR-0171）。
// 开发版路径不带空格，本地看不出问题，只有装到 `C:\Program Files\…` 才必现（0.1.0 的教训）。
{
  const ns = read("src-tauri", "src", "netsniff.rs");
  check(
    "防火墙规则：program= 不带内嵌引号，成功/失败都写日志并解码 OEM 报错（ADR-0171）",
    ns.includes('format!("program={exe}")') &&
      !ns.includes('program=\\"') &&
      /防火墙：入站放行规则已指向 \{exe\}/.test(ns) &&
      /防火墙：入站放行规则没放上/.test(ns) &&
      /fn decode_oem\(/.test(ns) &&
      /Win32_Globalization/.test(read("src-tauri", "Cargo.toml")),
  );
}
// 只读红线（ADR-0042 §8）：内存线只许 Query + Read，注入 / 挂钩 / 改内存一律不许出现
const memRs = read("src-tauri", "src", "memrounds.rs");
check(
  "内存线只读：只用 VirtualQueryEx + ReadProcessMemory，没有写内存 / 注入 / 挂钩",
  /VirtualQueryEx/.test(memRs) &&
    /ReadProcessMemory/.test(memRs) &&
    !/WriteProcessMemory|VirtualProtectEx|CreateRemoteThread|SetWindowsHookEx|NtWriteVirtualMemory/.test(memRs),
);
// 运行时版本闸（ADR-0183）：契约编进 exe，开扫前比两个文件大小，明确不一致就不起线程
const contract = JSON.parse(read("scripts", "il2cpp_contract.json"));
check(
  "版本闸读的是编译期内嵌的契约（两份指纹 + 客户端版本）",
  /include_str!\("\.\.\/\.\.\/scripts\/il2cpp_contract\.json"\)/.test(memRs) &&
    /struct ContractBuild/.test(memRs) &&
    /metadata_bytes/.test(memRs) &&
    /game_assembly_bytes/.test(memRs) &&
    typeof contract.build?.metadataBytes === "number" &&
    typeof contract.build?.gameAssemblyBytes === "number" &&
    /^\d+\.\d+/.test(contract.build?.clientVersion ?? ""),
);
check(
  "版本闸的判定是纯函数（三态），并且拦在起线程之前（ADR-0183 §3 / §4）",
  /fn judge_fingerprint\(expected: \(u64, u64\), actual: \(Option<u64>, Option<u64>\)\) -> &'static str/.test(
    memRs,
  ) &&
    /"ok"/.test(memRs) &&
    /"mismatch"/.test(memRs) &&
    // 闸在前：`build_check()` 与 mismatch 分支都排在第一次 `EPOCH.fetch_add` 之后的正常流程之前
    memRs.indexOf("let build = build_check();") > 0 &&
    memRs.indexOf("let build = build_check();") < memRs.indexOf("pub fn stop()"),
  // 拦下时清上一局内存侧状态（ADR-0072 同一个理由），并且写一行 `[build]` 日志
  /\[build\] 拒绝开扫/.test(memRs) &&
    /s\.phase = "build"\.into\(\)/.test(memRs) &&
    // 只读：版本闸只碰文件长度与进程映像路径
    /fn file_len\(path: &std::path::Path\) -> Option<u64>/.test(memRs) &&
    /QueryFullProcessImageNameW/.test(memRs),
);
check(
  "版本闸的结论上得了屏（ADR-0183 §5）：self_check 带 gameBuild、实况窗有「版本不符」、自检有「游戏版本」",
  /"gameBuild": memrounds::build_check\(\)/.test(libSrc) &&
    /gameBuild: \{/.test(read("src", "api.ts")) &&
    /export type LivePhase = .*"build"/.test(read("src", "liveRounds.ts")) &&
    /版本不符/.test(read("src", "liveRounds.ts")) &&
    /游戏版本/.test(selfCheckVue) &&
    /gameBuild\?\.state === "mismatch"/.test(selfCheckVue),
);

// 日志轮转与诊断导出（ADR-0184）
const selfCheckSrc = read("src", "components", "HudSelfCheck.vue");
check(
  "日志按 8 MB 轮转，两条日志入口共用一份实现（ADR-0184 §2）",
  /const LOG_MAX_BYTES: u64 = 8 << 20;/.test(libSrc) &&
    /const LOG_KEEP: usize = 2;/.test(libSrc) &&
    /fn rotate_needed\(len: u64\) -> bool/.test(libSrc) &&
    /fn rotate_logs\(dir: &std::path::Path\)/.test(libSrc) &&
    /fn append_log\(dir: &std::path::Path, msg: &str\)/.test(libSrc) &&
    // log_line 与 log_boot 都必须走同一份 append_log（别各写一套）：整个 lib.rs 只有一处开日志文件
    /append_log\(&dir, msg\)/.test(libSrc) &&
    /append_log\(&paths\.dir, msg\)/.test(libSrc) &&
    (libSrc.match(/OpenOptions::new\(\)/g) ?? []).length === 1,
);
check(
  "诊断导出：两条命令进命令表与 api.ts，自检面板两颗按钮，summary.json 带契约与自检（ADR-0184 §3 / §4）",
  /open_data_dir,/.test(libSrc) &&
    /export_diagnostics,/.test(libSrc) &&
    /fn open_data_dir\(app: tauri::AppHandle\)/.test(libSrc) &&
    /fn export_diagnostics\(app: tauri::AppHandle, meta: serde_json::Value\)/.test(libSrc) &&
    /"appVersion": env!\("CARGO_PKG_VERSION"\)/.test(libSrc) &&
    /"contract": memrounds::build_check\(\)/.test(libSrc) &&
    /"selfCheck": self_check\(app\.clone\(\)\)/.test(libSrc) &&
    // 不打包战绩：导出只拷 app.log 与滚过的几份
    !/matches/.test(libSrc.slice(libSrc.indexOf("fn export_diagnostics"), libSrc.indexOf("fn self_check"))) &&
    // 诊断包只留最近几份（一份最多约 24 MB）
    /const DIAG_KEEP: usize = 3;/.test(libSrc) &&
    /prune_diagnostics\(&root, DIAG_KEEP\)/.test(libSrc) &&
    /openDataDir: \(\) => invoke<string>\("open_data_dir"\)/.test(read("src", "api.ts")) &&
    /exportDiagnostics:/.test(read("src", "api.ts")) &&
    /导出诊断/.test(selfCheckSrc) &&
    /打开数据目录/.test(selfCheckSrc),
);

// 前端错误兜底（ADR-0185）：三条错误线进 app.log，白窗至少亮一句状态
const mainTs = read("src", "main.ts");
const indexHtml = read("index.html");
check(
  "前端三条错误线都接上，并且统一走 reportError（ADR-0185 §2）",
  /app\.config\.errorHandler = /.test(mainTs) &&
    /addEventListener\("unhandledrejection"/.test(mainTs) &&
    /addEventListener\("error"/.test(mainTs) &&
    // 三条线必须在 createApp 之前注册（main.ts 自身早期抛的错也要记上）
    mainTs.indexOf('addEventListener("error"') < mainTs.indexOf("createApp(Root)") &&
    /fn reportError|function reportError/.test(mainTs) &&
    /\[ui\] \$\{kind\} label=\$\{label\}/.test(mainTs),
);
check(
  "错误上报有限流与截断，日志通道本身坏了也不会递归（ADR-0185 §3）",
  /n === 1 \|\| n % 50 === 0/.test(mainTs) &&
    /\.slice\(0, 300\)/.test(mainTs) &&
    /function safeLog\(msg: string\) \{[\s\S]{0,200}try \{[\s\S]{0,200}invoke\("log_mark"/.test(mainTs) &&
    // 不许用「正在写就跳过」的重入保护：同一 tick 的两条错误会丢一条
    !/if \(logging\) return;/.test(mainTs),
);
check(
  "白窗有三种兜底：渲染风暴 / 加载失败 / 入口没跑（ADR-0185 §4 / §5）",
  // 10 s 内第三次才亮，且只认 data-booted（不按 #app 子节点判，覆盖层会误报）
  /stormCount >= 3/.test(mainTs) &&
    /dataset\.booted = "1"/.test(mainTs) &&
    /dataset\.booted = "failed"/.test(mainTs) &&
    /showFallback\(/.test(mainTs) &&
    /界面渲染异常/.test(mainTs) &&
    /界面没有渲染出来/.test(mainTs) &&
    /dataset\.booted\) return;/.test(indexHtml) &&
    /8000/.test(indexHtml) &&
    // 只写状态，不写操作引导（ADR-0063）
    !/请重启|请点击|点这里|右键/.test(mainTs + indexHtml),
);

// 启动闸（二）：没有 WebView2 运行时就不静默失败（ADR-0186）
{
  const wvMode = conf.bundle?.windows?.nsis?.webviewInstallMode;
  const wvType = typeof wvMode === "string" ? wvMode : (wvMode?.type ?? "downloadBootstrapper");
  const mainRs = read("src-tauri", "src", "main.rs");
  check(
    "启动闸（二）：没有 WebView2 运行时 → 一句话 + 退出码 1（ADR-0186）",
    // 闸排在单实例判定之前：连窗口都建不出来，没必要去写心跳
    /require_webview2_or_exit\(\)/.test(mainRs) &&
      mainRs.indexOf("require_webview2_or_exit()") < mainRs.indexOf("boot_plan()") &&
      /pub fn require_webview2_or_exit\(\)/.test(libSrc) &&
      // 注册表的键与顺序照抄 NSIS 脚本：同一个 GUID，先 WOW6432Node，再 HKLM，再 HKCU
      libSrc.includes('const WEBVIEW2_CLIENT_GUID: &str = "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"') &&
      libSrc.includes("SOFTWARE\\WOW6432Node\\Microsoft\\EdgeUpdate\\Clients") &&
      libSrc.indexOf("WOW6432Node") < libSrc.indexOf("HKEY_CURRENT_USER, r\"SOFTWARE\\Microsoft\\EdgeUpdate") &&
      // 文件系统兜底（固定运行时 / 绿色安装）
      libSrc.includes("Microsoft") &&
      /EdgeWebView/.test(libSrc) &&
      // 提示走 Win32 MessageBox：那时还没有 Tauri，也没有任何窗口
      /MessageBoxW/.test(libSrc) &&
      /std::process::exit\(1\)/.test(libSrc) &&
      // 自检能看到运行时版本
      /"webview2": webview2_version\(\)/.test(libSrc) &&
      /webview2: string \| null/.test(read("src", "api.ts")) &&
      /运行时/.test(selfCheckVue) &&
      // 安装模式维持 downloadBootstrapper（缺运行时由安装器补，包体不涨）
      wvType === "downloadBootstrapper",
  );
}

// 赛季闸（ADR-0187）：数据包与这一局不同季时，跨赛季会重排的表只写 id
{
  const netRs = read("src-tauri", "src", "netsniff.rs");
  check(
    "赛季闸的判据是「对局帧里的赛季 id」，关卡 id 不再写死 act3（ADR-0187 §2）",
    typeof contract.build?.actId === "string" &&
      contract.build.actId.startsWith("act") &&
      typeof contract.build?.dataVersion === "string" &&
      /act_id: Option<String>/.test(memRs) &&
      /fn judge_season\(expected: &str, observed: &\[String\]\) -> &'static str/.test(memRs) &&
      // 没有对局帧就不下结论（不能把「还没开局」判成换季）
      /if expected\.is_empty\(\) \|\| observed\.is_empty\(\) \{[\s\S]{0,120}"unknown"/.test(memRs) &&
      // 形状判据：`act<数字>autochess_m<数字>`，任何一季都认得出
      /pub fn act_of_stage_id\(s: &str\) -> Option<String>/.test(netRs) &&
      /fn is_stage_id\(s: &str\) -> bool \{\s*act_of_stage_id\(s\)\.is_some\(\)/.test(netRs) &&
      // 写死 act3 会把换季后的战场 id 整条丢掉（`stageId` 空 → 战场号空）
      !netRs.includes('strip_prefix("act3autochess_")') &&
      // 观测只从对局帧来：`save_scene` 是 300 / 802 的共同出口
      /crate::memrounds::note_scene_act\(&scene\.stage_id\)/.test(netRs) &&
      /pub fn note_scene_act\(stage_id: &str\)/.test(memRs),
  );
  check(
    "赛季闸的结论上得了屏：self_check 与快照都带 season，自检有「赛季」一行（ADR-0187 §3）",
    /"season": memrounds::season_check\(\)/.test(libSrc) &&
      /pub season: SeasonCheck/.test(memRs) &&
      /snap\.season = season_check\(\);/.test(memRs) &&
      /export interface SeasonCheck/.test(read("src", "api.ts")) &&
      /season: SeasonCheck;/.test(read("src", "api.ts")) &&
      /season\?: SeasonCheck \| null;/.test(read("src", "liveRounds.ts")) &&
      /赛季/.test(selfCheckVue) &&
      /season\.value\?\.state === "mismatch"/.test(selfCheckVue) &&
      // 面板那 4.5 s 一次的探测跟不上中途换季：这一行用父组件推来的实时快照
      /:season="live\?\.season \?\? null"/.test(hudSrc) &&
      // 每个赛季第一次看到时留一行日志，事后可查
      /\[season\] 对局赛季/.test(memRs),
  );
  check(
    "不同季时四张会重排的表降级成 id；棋子与干员的映射不动（ADR-0187 §4）",
    /const seasonMismatch = computed\(\(\) => live\.value\?\.season\?\.state === "mismatch"\)/.test(hudSrc) &&
      /function degradeSeasonTables\(\) \{/.test(hudSrc) &&
      // 盟约表留着枚举，只把名字 / 图标换成 id
      /name: b\.bondId/.test(hudSrc) &&
      /bandsFile\.value = null;/.test(hudSrc) &&
      /bandEffectsFile\.value = null;/.test(hudSrc) &&
      /bounties\.value = null;/.test(hudSrc) &&
      /choiceEffects\.value = null;/.test(hudSrc) &&
      // 数字盟约 id → bondId 的映射在换季时未知：不建索引，层数按「没读到」处理
      /if \(!seasonMismatch\.value\) \{\s*for \(const b of bonds\.value\)/.test(hudSrc) &&
      /watch\(seasonMismatch,/.test(hudSrc) &&
      // HUD 可能在这一局开打之后才打开：表加载完再补一次降级
      /if \(seasonMismatch\.value\) degradeSeasonTables\(\);/.test(hudSrc) &&
      // 设置页脚要能看出「数据包哪一季 / 这一局哪一季」
      /这一局 \{\{ seasonSeen/.test(hudSrc),
  );
}

// 数据包整包锁定（ADR-0188）：manifest 只认 777 个文件，锁覆盖整目录 1500+
{
  const hasLock = exists("scripts", "data-package.lock.json");
  const lock = hasLock ? JSON.parse(read("scripts", "data-package.lock.json")) : null;
  const fetchPs1 = read("scripts", "fetch_data.ps1");
  check(
    "数据包整包锁存在，且覆盖的文件比 manifest 多（ADR-0188 §2）",
    Boolean(lock) &&
      lock.kind === "sph-hud-data-lock" &&
      /^[0-9a-f]{64}$/.test(lock.digest ?? "") &&
      Number.isInteger(lock.fileCount) &&
      lock.fileCount > 1000 &&
      lock.manifestFileCount > 0 &&
      // 锁必须比 manifest 覆盖得多 —— 这正是它存在的理由
      lock.fileCount > lock.manifestFileCount &&
      Object.keys(lock.files ?? {}).length === lock.fileCount &&
      typeof lock.sourceCommit === "string" &&
      typeof lock.sourceDataVersion === "string",
    lock ? `${lock.fileCount} 文件 / manifest ${lock.manifestFileCount}` : "缺 scripts/data-package.lock.json",
  );
  check(
    "data:check 是两道（manifest + 整包），换包要显式 data:pin（ADR-0188 §3）",
    /\[switch\]\$Pin/.test(fetchPs1) &&
      /function Test-Lock/.test(fetchPs1) &&
      /function Write-Lock/.test(fetchPs1) &&
      /整包与锁一致/.test(fetchPs1) &&
      /多出文件/.test(fetchPs1) &&
      /内容变了/.test(fetchPs1) &&
      /pnpm data:pin/.test(fetchPs1) &&
      // 5.1 默认按 ANSI 读：锁是无 BOM 的 UTF-8，必须显式指定编码
      /-Encoding UTF8/.test(fetchPs1) &&
      /"data:pin":/.test(read("package.json")) &&
      exists("docs", "guides", "数据包复现.md"),
  );
  // 这两条是 CI 上才炸、本地复现不出来的环境约束（2026-12-13 第一次干跑就踩了）
  const ps1Bytes = fs.readFileSync(join(ROOT, "scripts", "fetch_data.ps1"));
  check(
    "fetch_data.ps1 带 UTF-8 BOM：Windows PowerShell 5.1 否则按 ANSI 读，中文注释会把解析打断",
    ps1Bytes[0] === 0xef && ps1Bytes[1] === 0xbb && ps1Bytes[2] === 0xbf,
  );
  check(
    "解包走 ZipArchive，不用 Expand-Archive -Force（那个三重载只有 .NET Core 有，CI 的 5.1 报 argument count 3）",
    !/^[ \t]*Expand-Archive\b/m.test(fetchPs1) &&
      /System\.IO\.Compression\.ZipFile/.test(fetchPs1) &&
      /System\.IO\.Compression\.ZipFileExtensions/.test(fetchPs1),
  );
  check(
    ".gitattributes 把行尾钉成 LF（CI 的 autocrlf=true 否则检出成 CRLF，按 \\n 匹配的断言会失效）",
    exists(".gitattributes") && /^\* text=auto eol=lf$/m.test(read(".gitattributes")),
  );
}

// 发行版冒烟 + CI（ADR-0189）：CDP 口默认关，只有设了环境变量才开（发行版也认）
{
  const smokeRel = exists("scripts", "smoke_release.ps1") ? read("scripts", "smoke_release.ps1") : "";
  const ci = exists(".github", "workflows", "ci.yml") ? read(".github", "workflows", "ci.yml") : "";
  check(
    "远程调试口只在设了环境变量时开，发行版也认（ADR-0189 §2）",
    // 不再有「release 里这是空函数」的 cfg 分支
    !/#\[cfg\(not\(debug_assertions\)\)\]\s*fn inject_devtools_port/.test(libSrc) &&
      /const ENV_DEVTOOLS_PORT: &str = "SPH_WEBVIEW_DEBUG_PORT";/.test(libSrc) &&
      /let port = std::env::var\(ENV_DEVTOOLS_PORT\)/.test(libSrc) &&
      /let Some\(port\) = port else \{ return \};/.test(libSrc) &&
      /inject_devtools_port\(&mut context\);/.test(libSrc) &&
      /--remote-debugging-port=\{port\}/.test(libSrc),
  );
  check(
    "发行版冒烟：对打出来的那个 exe 跑同一套 CDP 冒烟，先卡体积（ADR-0189 §3）",
    /"smoke:release":/.test(read("package.json")) &&
      smokeRel.length > 0 &&
      // 12 MB 空壳（`cargo build --release`）在第一步就被拦住
      /\$mb -lt 50/.test(smokeRel) &&
      /pnpm tauri build/.test(smokeRel) &&
      // 与 dev 的 9222 错开，避免两个实例互抢
      /\[int\]\$Port = 9223/.test(smokeRel) &&
      /node scripts\\dev_smoke\.mjs --port \$Port/.test(smokeRel) &&
      // 启动日志里的致命行也算失败
      /启动失败\|panic\|建不出窗口/.test(smokeRel),
  );
  check(
    "CI 只跑不需要游戏与数据包的那一半（ADR-0189 §4）",
    ci.length > 0 &&
      /runs-on: windows-latest/.test(ci) &&
      /pnpm build/.test(ci) &&
      /SPH_ALLOW_NO_DATA: "1"/.test(ci) &&
      /pnpm verify/.test(ci) &&
      /pnpm docs:check/.test(ci) &&
      /cargo test --lib/.test(ci) &&
      // 数据包 76 MB 不入库：CI 的**步骤**里不打安装器、不跑发行版冒烟（注释里提到不算）
      !/run:\s*pnpm tauri build/.test(ci) &&
      !/run:\s*pnpm smoke:release/.test(ci),
  );
}

// 许可与素材声明（ADR-0190）：代码 MIT，素材不授权，非官方 + 风险披露
{
  const license = exists("LICENSE") ? read("LICENSE") : "";
  const notice = exists("NOTICE.md") ? read("NOTICE.md") : "";
  const readme = read("README.md");
  check(
    "LICENSE 是标准 MIT 全文，覆盖代码与文档（ADR-0190 §1）",
    license.startsWith("MIT License") &&
      /Copyright \(c\) 2026/.test(license) &&
      /THE SOFTWARE IS PROVIDED "AS IS"/.test(license) &&
      // 不要往 MIT 正文里塞前言：许可识别工具要能直接认出来
      !/游戏素材|鹰角/.test(license),
  );
  check(
    "NOTICE.md 写清素材归属、不被 MIT 覆盖、非官方与风险自担（ADR-0190 §3 / §4）",
    notice.length > 0 &&
      /Hypergryph|鹰角/.test(notice) &&
      /不随 MIT 授权/.test(notice) &&
      /public\//.test(notice) &&
      /不入 git|不入库/.test(notice) &&
      /非官方/.test(notice) &&
      /风险自担/.test(notice) &&
      // MPL-2.0 那四个 crate 必须点名（文件级 copyleft，得说清「没改」）
      /MPL-2\.0/.test(notice) &&
      /cssparser/.test(notice) &&
      /Cargo\.lock/.test(notice),
  );
  check(
    "README 有「许可与声明」一节，链到两份文件（ADR-0190 §4）",
    /## 许可与声明/.test(readme) &&
      /\[MIT\]\(LICENSE\)/.test(readme) &&
      /\[NOTICE\.md\]\(NOTICE\.md\)/.test(readme) &&
      /非官方/.test(readme) &&
      /不写内存/.test(readme),
  );
}

// 面向玩家的发布物料（ADR-0191）
{
  const playerDocs = [
    ["docs", "player", "01-下载与安装.md"],
    ["docs", "player", "02-首次运行与权限.md"],
    ["docs", "player", "03-常见问题.md"],
    ["docs", "player", "04-反馈与问题报告.md"],
  ];
  const missing = playerDocs.filter((p) => !exists(...p)).map((p) => p.join("/"));
  const readme = read("README.md");
  const changelog = exists("CHANGELOG.md") ? read("CHANGELOG.md") : "";
  check(
    "玩家文档四篇 + 更新日志都在，README 有入口（ADR-0191 §2）",
    missing.length === 0 &&
      /^# 更新日志/.test(changelog) &&
      /## 0\.1\.0/.test(changelog) &&
      playerDocs.every((p) => readme.includes(p.join("/").replace("docs/", "docs/"))),
  );
  check(
    "issue 模板在，且把「预期行为」挡在提交之前（ADR-0191 §2）",
    exists(".github", "ISSUE_TEMPLATE", "bug_report.yml") &&
      exists(".github", "ISSUE_TEMPLATE", "config.yml") &&
      /诊断包/.test(read(".github", "ISSUE_TEMPLATE", "bug_report.yml")) &&
      /常见问题/.test(read(".github", "ISSUE_TEMPLATE", "config.yml")),
  );
  check(
    "发行元数据不与「非官方」冲突：publisher / authors / 前台行（ADR-0191 §3 / §4）",
    // 发布者不能叫 arknights（实机装出来过这个值，等于暗示是官方）
    (conf.bundle?.publisher ?? "") === "StrongholdProtocolHud" &&
      !/^authors = \["you"\]/m.test(read("src-tauri", "Cargo.toml")) &&
      /foregroundFullscreen \? "游戏（独占全屏）"/.test(selfCheckVue) &&
      /fgTip/.test(selfCheckVue),
  );
}

// 不做代码签名，用发布页哈希替代（ADR-0196）
{
  const checksums = exists("scripts", "gen_checksums.mjs") ? read("scripts", "gen_checksums.mjs") : "";
  const faq = read("docs/player/03-常见问题.md");
  const adr0182 = read("docs/adr/0182-elevation-required-at-launch.md");
  const docsAll = [faq, read("docs/player/04-反馈与问题报告.md"), read("CHANGELOG.md")].join("\n");
  check(
    "未签名发行件用 SHA256SUMS 核对：脚本 / 入口 / 文档一致（ADR-0196 §2）",
    checksums.length > 0 &&
      /createHash\("sha256"\)/.test(checksums) &&
      /SHA256SUMS\.txt/.test(checksums) &&
      /"checksums":/.test(read("package.json")) &&
      /^SHA256SUMS\.txt$/m.test(read(".gitignore")) &&
      // 玩家文档要给得出核对命令，而不是只说「核对哈希」
      /Get-FileHash/.test(faq) &&
      /SHA256SUMS\.txt/.test(faq) &&
      // 不再承诺「以后签名了这条就消失」
      !/有证书之后这一条会消失/.test(docsAll) &&
      /长期决定/.test(docsAll) &&
      // 老 ADR 里那句「只能靠代码签名解决」要指向本条
      /ADR-0196/.test(adr0182),
  );
}

// ── 6. 数据包（public/，不入库；没导入时明确报错而不是白屏）──
//
// 干净检出上没有 `public/`（76 MB 不入库）。CI 用 `SPH_ALLOW_NO_DATA=1` 跳过这一组，
// 其余断言照跑；**本地不加这个变量时，缺数据包就是失败**（发版前必须导入，见 ADR-0188）。
const hasData = exists("public", "manifest.json");
if (!hasData && process.env.SPH_ALLOW_NO_DATA === "1") {
  notes.push("note SPH_ALLOW_NO_DATA=1：跳过数据包那组断言（干净检出上没有 public/）");
} else {
  check("数据包已导入（public/manifest.json）", hasData, hasData ? "" : "先 pnpm data -From <旧仓 apps/hud/public>");
}
if (hasData) {
  const manifest = JSON.parse(read("public", "manifest.json"));
  check(
    "manifest 来自旧仓、带源 commit 与文件哈希表",
    manifest.kind === "sph-hud-data" &&
      typeof manifest.sourceCommit === "string" &&
      Object.keys(manifest.files ?? {}).length > 700,
    `${manifest.sourceCommit} / ${Object.keys(manifest.files ?? {}).length} 文件`,
  );
  const levels = JSON.parse(read("public", "data", "autochess_levels.json"));
  check("关卡产物在（15 回合排期与棋盘都靠它）", Array.isArray(levels.levels) && levels.levels.length > 50);

  // ADR-0068：机变档的代号翻成人话（R11 的 `allybuff_select_1` / `chess_item_*` 不再只显示代号）。
  // 数据侧钉「条数 + 三张实机卡的名字与正文」，代码侧钉「两处查表都还在、悬赏那一路没被抢」。
  if (exists("public", "data", "autochess_choice_effects.json")) {
    const choice = JSON.parse(read("public", "data", "autochess_choice_effects.json"));
    const eff = new Map((choice.effects ?? []).map((e) => [e.key, e]));
    const ch = new Map((choice.choices ?? []).map((c) => [c.key, c]));
    check(
      "机变档数据：95 条档位 + 31 条非悬赏奖励（ADR-0068）",
      choice.choiceCount === 95 &&
        choice.effectCount === 31 &&
        (choice.effects ?? []).length === 31 &&
        (choice.choices ?? []).length === 95,
      `${choice.choiceCount} / ${choice.effectCount}`,
    );
    check(
      "三张实机卡翻成卡名 + 卡面正文（allybuff_select_1/2_10/7_9）",
      eff.get("allybuff_select_1")?.name === "列装" &&
        eff.get("allybuff_select_1")?.desc.includes("2件随机1阶装备") &&
        eff.get("allybuff_select_2_10")?.name === "艾雅法拉的盟誓" &&
        eff.get("allybuff_select_7_9")?.name === "伊比利亚驰援" &&
        eff.get("allybuff_select_7_9")?.desc.includes("伊比利亚"),
    );
    check(
      "档位名对上（hardbuff_select_1 = 战术决策 / equip_free_2 = 道具补给 / artifact_paid_3 = 机密商店）",
      ch.get("hardbuff_select_1")?.name === "战术决策" &&
        ch.get("equip_free_2")?.name === "道具补给" &&
        ch.get("artifact_paid_3")?.name === "机密商店" &&
        ch.get("bounty_hunter_9")?.name === "悬赏决策",
    );
  }
  const dataSrc = read("packages", "sph-kit", "src", "data.ts");
  const typeSrc = read("packages", "sph-kit", "src", "dataTypes.ts");
  check(
    "机变档数据接进 dataApi + 类型（AutochessChoiceEffectsFile）",
    /autochessChoiceEffects:\s*\(\)/.test(dataSrc) &&
      /loadJson<AutochessChoiceEffectsFile>\("autochess_choice_effects"\)/.test(dataSrc) &&
      /export interface AutochessChoiceEffectsFile/.test(typeSrc) &&
      /export interface ChoiceEffectEntry/.test(typeSrc) &&
      /export interface ChoiceInfoEntry/.test(typeSrc),
  );
  check(
    "选卡人话走内核：RecPickReward + label（敌人名 > 奖励名 > 卡标题 > id）+ rewardOf 口子",
    /export interface RecPickReward/.test(recKernel) &&
      /kind: "equip" \| "spell" \| "buff" \| "choice"/.test(recKernel) &&
      /label: string;/.test(recKernel) &&
      /rewardOf\?\(key: string\): RecPickReward \| null/.test(recKernel) &&
      /label: enemyId \? look\?\.nameOf\(enemyId\) \?\? enemyId : reward\?\.name \?\? card\?\.title \?\? p\.unitId/.test(
        recKernel,
      ),
  );
  check(
    "记录板选卡行：装备画客户端图标 + 名字 + 阶数，策略奖励写「策」，悬停给卡面正文",
    /function recPickTip\(k: RecPickView\)/.test(hudSrc) &&
      /kind="item"[\s\S]{0,120}rec-pick-face/.test(hudSrc) &&
      /k\.reward\.kind === "buff" \? "策"/.test(hudSrc) &&
      /k\.reward\?\.tier/.test(hudSrc) &&
      // 老写法（把代号当名字）不许回来
      !/k\.enemyId \? k\.name : \(k\.card \?\? k\.unitId\)/.test(hudSrc),
  );
  check(
    "悬赏块：非悬赏档铺成三列网格（bountyOtherSlots）+ 档名「本档：…」+ 选卡行也翻人话",
    /const bountyOtherSlots = computed/.test(hudSrc) &&
      /本档：\$\{bountyOther\.kind\}（\$\{bountyOther\.count\} 项）/.test(hudSrc) &&
      /choiceInfoByKey\.value\.get\(nb\.spId\)\?\.name/.test(hudSrc) &&
      /describePick\(s\.unitId\)/.test(hudSrc) &&
      /function pickRewardOf\(key: string\): RecPickReward \| null/.test(hudSrc) &&
      /function describePick\(unitId: string\)/.test(hudSrc),
  );
  check(
    "悬赏卡那一路没被抢：先查 autochess_bounties.json，再查非悬赏奖励",
    /const card = recBountyByKey\.value\.get\(unitId\) \?\? null;/.test(hudSrc) &&
      /const reward = pickRewardOf\(unitId\);/.test(hudSrc) &&
      /bountyEntriesOf\(bounties\.value, run\.value\.bountyKeys\)/.test(hudSrc),
  );
}

// ── 7. 文档：规格书必须与代码引用一致，且不带开发过程叙事 ──
const docFiles = [];
(function walk(dir) {
  for (const e of fs.readdirSync(join(ROOT, dir), { withFileTypes: true })) {
    const rel = `${dir}/${e.name}`;
    if (e.isDirectory()) walk(rel);
    else if (e.name.endsWith(".md")) docFiles.push(rel);
  }
})("docs");
check("docs/ 有规格书（ADR + research + guides）", docFiles.length >= 30, `${docFiles.length} 篇`);

// ADR 编号唯一（2026-12-13：整理过三对历史撞号 —— 覆盖层那批 0170/0171/0172 各自与
// 「出怪卡攻击性 / 网络旁路 / 棋子档位」同号，已改成 0197/0198/0199 并在篇首注明原编号）。
// 编号只增不重编：撞号会让「见 ADR-0170」指向两份东西，所以这里要求严格唯一。
{
  const adrRel = docFiles.filter((rel) => rel.startsWith("docs/adr/"));
  const byNo = new Map();
  for (const rel of adrRel) {
    const no = /docs\/adr\/(\d{4})-/.exec(rel)?.[1];
    if (!no) continue;
    byNo.set(no, [...(byNo.get(no) ?? []), rel]);
  }
  const dup = [...byNo.entries()].filter(([, list]) => list.length > 1);
  check(
    "ADR 编号唯一（编号只增不重编）",
    dup.length === 0,
    dup.map(([no, list]) => `${no}: ${list.join(" / ")}`).join("；"),
  );

  // 改号之后最容易留下的错：某个地方还把旧号当「覆盖层那批」用（语义对不上，光看文件存在发现不了）。
  // 这三处措辞是那批 ADR 的特征搭配，钉住它们不再出现。
  const ozSources = ["src", "src-tauri/src", "scripts", "docs"].flatMap(function walkDir(dir) {
    return fs.readdirSync(join(ROOT, dir), { withFileTypes: true }).flatMap((e) => {
      const rel = `${dir}/${e.name}`;
      if (e.isDirectory()) return walkDir(rel);
      return /\.(ts|vue|rs|mjs|ps1|md)$/.test(e.name) ? [rel] : [];
    });
  });
  const stale = ozSources
    // 两处合法的例外：断言自己的正则（写在 verify_hud 里），以及记录这次映射的那篇 ADR（要引用旧号）
    .filter(
      (rel) => rel !== "scripts/verify_hud.mjs" && rel !== "docs/adr/0200-adr-renumbering-policy.md",
    )
    .filter((rel) => /ADR-0170 取证|ADR-0171 影子模式|ADR-0172 解析投影/.test(read(...rel.split("/"))));
  check(
    "覆盖层那批 ADR 的旧号不再被当作文档编号使用（0170/0171/0172 → 0197/0198/0199）",
    stale.length === 0,
    stale.join("；"),
  );
  // 三篇改号的文件要在篇首写明原编号，否则「ADR-0170」到底指哪篇又说不清了
  const noted = [
    ["0197-camera-option-table-probe.md", "ADR-0170", "ADR-0197"],
    ["0198-route-shadow-projection.md", "ADR-0171", "ADR-0198"],
    ["0199-overlay-analytic-projection-only.md", "ADR-0172", "ADR-0199"],
  ].every(([file, oldNo, newNo]) => {
    const text = read("docs/adr", file).slice(0, 800);
    return text.includes(`原编号 ${oldNo}`) && text.includes(newNo);
  });
  check("改号的三篇 ADR 篇首注明了原编号与新编号", noted);
}

const indexSrc = read("docs", "README.md");
const indexLinks = [...indexSrc.matchAll(/\]\(\.\/([^)#]+?)(?:#[^)]*)?\)/g)].map((m) => m[1]);
check(
  "docs/README.md 里的每条相对链接都能解析到文件",
  indexLinks.length > 0 && indexLinks.every((l) => exists("docs", l)),
  indexLinks.filter((l) => !exists("docs", l)).join(", "),
);
const missingIndex = docFiles.filter(
  (rel) => rel !== "docs/README.md" && !indexLinks.includes(rel.slice("docs/".length)),
);
check("每一篇文档都在索引里登记（新增文档必须同步 docs/README.md）", missingIndex.length === 0, missingIndex.join(", "));

// 代码里引用的文档必须真实存在（拆仓后最容易留下死链）
const codeSources = [
  ...["lib.rs", "hud.rs", "win.rs", "memrounds.rs", "netsniff.rs", "config.rs", "instance.rs", "main.rs"].map((f) =>
    read("src-tauri", "src", f),
  ),
  read("README.md"),
];
const citedAdr = [...new Set(codeSources.flatMap((s) => [...s.matchAll(/docs\/adr\/(\d{4})/g)].map((m) => m[1])))];
check(
  "代码引用的每个 ADR 编号都有对应文件",
  citedAdr.every((n) => docFiles.some((f) => f.startsWith(`docs/adr/${n}`))),
  citedAdr.filter((n) => !docFiles.some((f) => f.startsWith(`docs/adr/${n}`))).join(", "),
);
// 取证笔记只在私有仓（ADR-0201）：公开仓里这些引用是**已知断链**，README 有说明，不当失败
const citedResearch = [
  ...new Set(codeSources.flatMap((s) => [...s.matchAll(/docs\/research\/([^`\s)）]+\.md)/g)].map((m) => m[1]))),
].filter((f) => !/xxx|<|>/.test(f));
check(
  "代码引用的每篇 research 都存在（取证笔记不随公开仓发布时跳过）",
  !exists("docs", "research") || (citedResearch.length > 0 && citedResearch.every((f) => exists("docs", "research", f))),
  citedResearch.filter((f) => !exists("docs", "research", f)).join(", "),
);

// 过程叙事（订正史 / 试错史 / 待办）不进规格书
const PROCESS_WORDS = ["订正", "勘误", "踩坑", "第一版", "改回", "走过弯路", "补记", "TODO", "待办"];
const dirty = [];
for (const rel of docFiles) {
  const text = read(...rel.split("/"));
  const hit = PROCESS_WORDS.filter((w) => text.includes(w));
  if (hit.length) dirty.push(`${rel}(${hit.join("/")})`);
}
check("文档里没有订正史 / 试错史 / 待办叙事", dirty.length === 0, dirty.slice(0, 5).join(", "));

const noConclusion = docFiles.filter((rel) => !/>\s*\*\*(结论|决定)\*\*/.test(read(...rel.split("/")).slice(0, 1500)));
check("每篇文档开头都有「> **结论**」或「> **决定**」", noConclusion.length === 0, noConclusion.join(", "));

// 敌人数值加成：舍入口径与采集 / 对表脚本（2026-12-02）
const scaleSrc = read("src", "autochessScale.ts");
check(
  "加成舍入用银行家算法（roundHalfEven，.5 取偶）",
  /export function roundHalfEven/.test(scaleSrc) &&
    /hp: roundHalfEven\(hp\)/.test(scaleSrc) &&
    /atk: roundHalfEven\(atk\)/.test(scaleSrc),
);
check(
  "12-23 重测表（ADR-0242）：终极生命 / 攻击因子与逐回合中位数 fixture 在",
  /const MEASURED_HP_FACTORS = \[1\.2, 1\.2, 1\.05, 1\.2, 1\.25, 1\.2, 1\.2, 1\.15, 1\.2, 1\.3, 1\.2, 1\.25, 1\.1, 1\.15, 1\.2\];/.test(
    scaleSrc,
  ) &&
    /const MEASURED_ATK_FACTORS = \[1\.1, 1\.1, 1\.0, 1\.1, 1\.0, 1\.1, 1\.05, 1\.05, 1\.0, 1\.05, 1\.1, 1\.0, 1\.05, 1\.1, 1\.0\];/.test(
      scaleSrc,
    ) &&
    exists("scripts", "fixtures", "autochess_scale_samples_2026-12-23.json"),
);
check(
  "敌人数值采集 / 对表脚本在",
  exists("scripts", "collect_enemy_stats.mjs") && exists("scripts", "verify_enemy_scale.mjs"),
);
{
  const libSrc = read("src-tauri", "src", "lib.rs");
  const cmdStart = libSrc.match(/fn enemy_stats_start\(app: tauri::AppHandle\) -> memrounds::Snapshot \{[\s\S]*?\n\}/)?.[0] ?? "";
  const cmdStop = libSrc.match(/fn enemy_stats_stop\(app: tauri::AppHandle\) -> memrounds::Snapshot \{[\s\S]*?\n\}/)?.[0] ?? "";
  const memStart = memSrc.match(/pub fn enemy_stats_start\(app: tauri::AppHandle\) \{[\s\S]*?\n\}/)?.[0] ?? "";
  const memStop = memSrc.match(/pub fn enemy_stats_stop\(\) \{[\s\S]*?\n\}/)?.[0] ?? "";
  const setupCalls = libSrc.match(/memrounds::enemy_stats_start\(app\.handle\(\)\.clone\(\)\);/g) ?? [];
  check(
    "四维采样仅 debug 构建启用（ADR-0243）：setup 带 cfg、命令 / 函数 release 早退、enemy-stats 仍在",
    setupCalls.length === 1 &&
      /#\[cfg\(debug_assertions\)\]\s*memrounds::enemy_stats_start\(app\.handle\(\)\.clone\(\)\);/.test(libSrc) &&
      /#\[cfg\(debug_assertions\)\]\s*memrounds::enemy_stats_start\(app\);/.test(cmdStart) &&
      /#\[cfg\(not\(debug_assertions\)\)\]\s*let _ = app;/.test(cmdStart) &&
      /#\[cfg\(debug_assertions\)\][\s\S]*memrounds::enemy_stats_stop\(\);[\s\S]*#\[cfg\(not\(debug_assertions\)\)\][\s\S]*let _ = app;/.test(cmdStop) &&
      /if !cfg!\(debug_assertions\) \{\s*let _ = app;\s*return;\s*\}/.test(memStart) &&
      /if !cfg!\(debug_assertions\) \{\s*return;\s*\}/.test(memStop) &&
      /fn append_enemy_stats/.test(memSrc) &&
      /enemy-stats/.test(memSrc),
  );
}
{
  const sampleTs = read("src", "liveRounds.ts");
  const collect = read("scripts", "collect_enemy_stats.mjs");
  check(
    "敌人采样增加攻速 / 移速（ADR-0241）：同一 Attributes 数组，写盘 / 类型 / 现场脚本接线",
    /pub move_speed: f64/.test(memSrc) &&
      /pub attack_speed: f64/.test(memSrc) &&
      /cached_off: Option<usize>/.test(memSrc) &&
      (memSrc.match(/let \(max_hp, atk, def, res, attack_speed\) = \(v\(0\), v\(1\), v\(2\), v\(3\), v\(7\)\)/g) ?? [])
        .length === 2 &&
      (memSrc.match(/\.and_then\(\|a\| fp_decode\(h, a as usize \+ 0x20 \+ 6 \* 0x28\)\)/g) ?? [])
        .length === 2 &&
      /e\.move_speed = s\.move_speed/.test(memSrc) &&
      /e\.attack_speed = s\.attack_speed/.test(memSrc) &&
      /"moveSpeed": s\.move_speed/.test(memSrc) &&
      /"attackSpeed": s\.attack_speed/.test(memSrc) &&
      /moveSpeed: number/.test(sampleTs) &&
      /attackSpeed: number/.test(sampleTs) &&
      /moveSpeed: s\.moveSpeed/.test(collect) &&
      /attackSpeed: s\.attackSpeed/.test(collect),
  );
}

// 敌人四维的内存读数不上屏，只报异常（ADR-0101）
const statusSrc = read("src", "hudStatus.ts");
check(
  "四维读数不上屏：卡片上没有实测值括号（statWithMemory / memStatOf 已删），转储里也不再摊开",
  !/statWithMemory|memStatOf/.test(hudSrc) &&
    !/statWithMemory|memStatOf/.test(statusSrc) &&
    !/内存实测 \$\{/.test(hudSrc) &&
    !/enemyStats/.test(read("src", "hudDebug.ts")),
);
check(
  "四维读数只报异常：HUD 接在 rounds-update 上、去重后写 app.log（行为见快照状态断言）",
  // 前端接在 `rounds-update` 那一份读数上，去重后才落日志
  /enemyStatAnomalyOf\(/.test(hudSrc) &&
    /statAnomalyLogged/.test(hudSrc) &&
    /api\.logMark\(a\.line\)/.test(hudSrc) &&
    // 图鉴没读到就不比，免得每只都报「图鉴里没有这只」
    /!\s*list\.length\s*\|\|\s*!enemyFile\.value/.test(hudSrc),
);
check(
  "四维对表用同一个回合的倍率（predictedStatsOf 收回合参数，不读 roundScale）",
  /function predictedStatsOf\(enemyId: string, round: number\)/.test(hudSrc) &&
    /scaleAtRound\(round\)/.test(hudSrc) &&
    /predictedStatsOf\(s\.enemyId, round\)/.test(hudSrc),
);
check(
  "四维读数仍落盘供对表（enemy-stats/*.jsonl 那条路没被一起删掉）",
  /enemy-stats/.test(read("src-tauri", "src", "memrounds.rs")) && exists("scripts", "verify_enemy_scale.mjs"),
);

// 关卡覆盖值（ADR-0205）：卫戍在关卡层改过的四维先覆盖、再乘回合倍率，UI 标「覆盖」
const ovSrc = read("src", "enemyOverrides.ts");
check(
  "覆盖表在：模式级 7 条（level_autochess_enemy_data）+ 关卡级（h07_08 / h08_04 的队长 24000）",
  /level_autochess_enemy_data/.test(ovSrc) &&
    /enemy_1362_dfat: \{ atk: 900 \}/.test(ovSrc) &&
    /enemy_1362_dfat_2: \{ atk: 1100 \}/.test(ovSrc) &&
    /enemy_1226_dklord_2: \{ atk: 950 \}/.test(ovSrc) &&
    /enemy_10067_ftsjc: \{ atk: 400 \}/.test(ovSrc) &&
    /h07_08: \{ enemy_1111_ucommd_2: \{ hp: 24000 \} \}/.test(ovSrc) &&
    /h08_04: \{/.test(ovSrc) &&
    // `_s` 变体与本体分开存：h07_06 的 aclionk 在数据里本来就是两个值
    /h07_06_s: \{ enemy_9032_aclionk: \{ hp: 15000 \} \}/.test(ovSrc),
);
check(
  "覆盖是白值不是倍率：scaledStats 第三参先换白值再乘倍率，预测按「那一回合的关卡」查",
  /over\?: StatOverride \| null/.test(scaleSrc) &&
    /const baseHp = over\?\.hp \?\? lv\.maxHp/.test(scaleSrc) &&
    /const baseAtk = over\?\.atk \?\? lv\.atk/.test(scaleSrc) &&
    /function overrideAt\(enemyId: string, round: number\)/.test(hudSrc) &&
    /levelAtRound\(round\)\?\.levelId/.test(hudSrc) &&
    /scaledStats\(lv, scaleAtRound\(round\), over\?\.stats \?\? null\)/.test(hudSrc),
);
check(
  "UI 标「覆盖」：出怪卡 / 首领卡 / 悬赏卡三处徽标 + 详情卡回合页（EnemySheet 徽标、`*` 与说明行）",
  /cardOverrideOf\(c\.id\)[\s\S]{0,240}?OVERRIDE_BADGE/.test(hudSrc) &&
    /cardOverrideOf\(runBossEnemyId\)[\s\S]{0,240}?OVERRIDE_BADGE/.test(hudSrc) &&
    /o\.override[\s\S]{0,160}?OVERRIDE_BADGE/.test(hudSrc) &&
    /:override="detailFrom === 'card' \? overrideAt\(detail\.id, run\.round\) : null"/.test(hudSrc) &&
    /OVERRIDE_BADGE/.test(read("src", "components", "EnemySheet.vue")) &&
    /roundOverride/.test(read("src", "components", "EnemySheet.vue")) &&
    /ov-note/.test(read("src", "components", "EnemySheet.vue")),
);

// 悬赏卡对齐出怪卡（ADR-0102）：同一套 `.st-*` 结构 + 同一套卡片外壳 + 两列
check(
  "悬赏卡与出怪卡同一套卡：四段都用 `.st-top / .st-face / .st-name / .st-meta / .st-stats / .st-stat`",
  /class="bounty-card now"[\s\S]{0,700}?class="st-top"[\s\S]{0,400}?class="st-face"[\s\S]{0,400}?class="st-name"/.test(hudSrc) &&
    /class="bounty-card mine"[\s\S]{0,700}?class="st-top"[\s\S]{0,400}?class="st-name"/.test(hudSrc) &&
    /class="bounty-card"[\s\S]{0,1200}?class="st-top"[\s\S]{0,1400}?class="st-stats"/.test(hudSrc) &&
    /class="st-face bounty-glyph"/.test(hudSrc),
);
check(
  "悬赏里的飞行怪也能「上屏」：卡上那枚路线 chip 接到 overlay（ADR-0071）",
  /bountyNow\.value\.some\(\(o\) => o\.enemyId === enemyId\)[\s\S]{0,400}?bountyMine\.value\.some/.test(hudSrc) &&
    /class="bounty-card now"[\s\S]{0,1500}?toggleRouteOverlay\(o\.enemyId\)/.test(hudSrc) &&
    /class="bounty-card"[\s\S]{0,2000}?toggleRouteOverlay\(o\.entry\.enemyId\)/.test(hudSrc),
);
check(
  "悬赏卡外壳与出怪卡一致：圆角薄卡（无切角 / 无渐变）+ 两列、卡内不再另做让步",
  /\.bounty-grid \{[^}]*grid-template-columns: repeat\(2, minmax\(0, 1fr\)\);/.test(hudSrc) &&
    /\.bounty-card \{[^}]*border-radius: 4px;/.test(hudSrc) &&
    /\.bounty-card \{[^}]*background: rgba\(255, 255, 255, 0\.025\);/.test(hudSrc) &&
    !/\.bounty-card \{[^}]*clip-path/.test(hudSrc) &&
    !/\.bounty-card \{[^}]*linear-gradient/.test(hudSrc) &&
    // 旧的居中大图标 / 金色数值那一套 class 已下线；三列时代的让步（角标 / 两行名 / 四行四维）也下线
    !/\.bounty-face \{|\.bounty-name|\.bounty-stat |\.bounty-top/.test(hudSrc) &&
    !/bounty-face-box|bounty-count/.test(hudSrc) &&
    !/\.bounty-card \.st-stats \{[^}]*display: block;/.test(hudSrc) &&
    !/\.bounty-card \.st-name/.test(hudSrc),
);
check(
  "实况窗的生命值一律万位缩写（ADR-0103）：`compactStat` 三处（出怪 / 首领 / 悬赏）+ 悬停补原值",
  /export function compactStat\(/.test(read("src", "autochessScale.ts")) &&
    /< 10_000/.test(read("src", "autochessScale.ts")) &&
    // 出怪卡与首领卡共用 `statCellsOf`，那里也走 compactStat
    /function statCellsOf\([\s\S]{0,900}?compactStat\(v\)/.test(hudSrc) &&
    // 悬赏卡
    /function bountyStatsOf\([\s\S]{0,1400}?compactStat\(exact\)/.test(hudSrc) &&
    // 缩过的数把原值缀进悬停
    /compactStat\(exact\) === String\(exact\)/.test(hudSrc) &&
    /`\$\{tip\} = \$\{v\}`/.test(hudSrc),
);

// 实况窗的详情页（ADR-0104）：样式与图鉴那一页一致，只有底板和配色不同
check(
  "实况窗详情页与图鉴页同一个样式：不覆盖 `EnemySheet` 内部（小标题 / 页签 / 四维表都一样）",
  !/\.hud\.live \.detail-card :deep\(/.test(hudSrc) &&
    // 图鉴那一页的 `EnemySheet` 原样（小标题仍是 11px 金色、页签方框、四维金数字）
    /\.sheet-h \{[^}]*color: var\(--ak-gold\);/.test(read("src", "components", "EnemySheet.vue")) &&
    /\.stat b \{[^}]*color: var\(--ak-gold-hi\);/.test(read("src", "components", "EnemySheet.vue")),
);
check(
  "实况窗详情页只换底板：圆角薄卡（无通栏金线）+ 头部尺寸与图鉴页同档（44 / 11px / 24px）",
  /\.hud\.live \.detail-card \{[^}]*border-radius: 6px;/.test(hudSrc) &&
    /\.hud\.live \.detail-card \{[^}]*border-top-width: 1px;/.test(hudSrc) &&
    /\.hud\.live \.detail-card \{[^}]*border-top-color: rgba\(234, 230, 218, 0\.1\);/.test(hudSrc) &&
    /\.hud\.live \.detail-avatar \{[^}]*width: 44px;/.test(hudSrc) &&
    /\.hud\.live \.detail-sub \{[^}]*font-size: 11px;/.test(hudSrc) &&
    /\.hud\.live \.detail-mask \.chip-btn \{[^}]*height: 24px;/.test(hudSrc) &&
    // 信息窗那套整页样式还在（没被一起改掉）
    /\.hud\.info \.detail-card \{[^}]*background: transparent;/.test(hudSrc),
);

// 用户 2026-12-06：「盟约列尽量宽」「标题和内容要对齐」—— 列宽收窄数字列、表头挂同一套对齐类
check(
  "回合表：盟约列吃剩余宽度、数字列收窄、列间距 4；除盟约外一律居中，表头与内容同一套类",
  /<col class="c-r" \/>[\s\S]{0,160}?<col \/>/.test(hudSrc) &&
    /\.ia-table \.c-r \{[^}]*width: 40px;/.test(hudSrc) &&
    /\.ia-table \.c-n \{[^}]*width: 40px;/.test(hudSrc) &&
    /\.ia-table th \{[^}]*padding: 6px 4px;/.test(hudSrc) &&
    /\.ia-table td \{[^}]*padding: 6px 4px;/.test(hudSrc) &&
    // 四个非盟约列（th 与 td 都在内）居中，且没有残留的右对齐
    /\.ia-table th\.c-r,\s*\.ia-table td\.c-r,\s*\.ia-table th\.c-n,\s*\.ia-table td\.c-n \{\s*text-align: center;/.test(
      hudSrc,
    ) &&
    !/\.ia-table (th|td)\.c-n \{[^}]*text-align: right;/.test(hudSrc) &&
    /<th class="c-r">回合<\/th>/.test(hudSrc) &&
    /<th class="c-n">商店<\/th>/.test(hudSrc) &&
    /<th class="c-n wide">漏<\/th>/.test(hudSrc) &&
    /<th class="c-n wide"[^>]*>兜<\/th>/.test(hudSrc),
);
// 用户 2026-12-06：「棋子头像可以大一点，每个棋子有两个装备栏，放在头像下方（大丑 6 个）」
check(
  "布阵模板：一名干员一块（头像 32 + 下方装备栏），栏位按规则画满（空槽行为见记录视图断言）",
  /class="ia-slot-unit"/.test(hudSrc) &&
    /class="ia-slots"/.test(hudSrc) &&
    /class="ia-slot"/.test(hudSrc) &&
    /\.ia-unit \{[^}]*width: 32px;/.test(hudSrc) &&
    /\.ia-slot \{[^}]*width: 15px;/.test(hudSrc),
);

// 用户 2026-12-06：「场上最多 8、9 个棋子，剩下的应该在备战区，能区分吗？」
// → 站位表（`ChessPositionInfo`）非负 = 上阵、负数 = 备战区；读不到就退回「全画布阵」。
check(
  "布阵 / 备战区按站位分（ADR-0107）：Rust 不过滤 position、原值无条件入档、两道自检",
  /pub pos_known: bool/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /fn positions_of_list\(/.test(read("src-tauri", "src", "memrounds.rs")) &&
    !/\(0\.\.=200\)\.contains\(&pos\)/.test(read("src-tauri", "src", "memrounds.rs")) &&
    // 原值**读到就记**（`pos = *p` 不在自检分支里），`posKnown` 才是可信标记
    /if let Some\(\(_, p, d\)\) = pos_entries\.iter\(\)\.find/.test(
      read("src-tauri", "src", "memrounds.rs"),
    ) &&
    /c\.pos = \*p;/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /foreign \* 4 <= pos_entries\.len\(\)/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /\(1\.\.=12\)\.contains\(&on_field\)/.test(read("src-tauri", "src", "memrounds.rs")) &&
    // `0` = 没摆放，不算上阵（用户 2026-12-06：「这把没有人事部文档，场上最多 8 人」）
    /entry_of\.get\(&c\.inst\)\.map\(\|p\| \*p > 0\)/.test(read("src-tauri", "src", "memrounds.rs")) &&
    // 日志探针已退役：明细在 `matches\*.json` 的 `chess[].pos` / `posKnown` 里
    !/fn capture_prep_positions\(/.test(read("src-tauri", "src", "memrounds.rs")) &&
    !/\[prep-pos\] R\{round\}/.test(read("src-tauri", "src", "memrounds.rs")),
);
check(
  "布阵 / 备战区按站位分（ADR-0107）：前端按 `posKnown` + `pos` 分，三排同一套块，道具跟着载体走",
  /posKnown\?: boolean;/.test(read("src", "liveRounds.ts")) &&
    /posKnown: boolean;/.test(recKernel) &&
    /posKnown: c\.posKnown === true/.test(recKernel) &&
    /const placed = ops\.some\(\(o\) => o\.posKnown\)/.test(recKernel) &&
    /!placed \|\| \(op\.posKnown && op\.pos > 0\)/.test(recKernel) &&
    // 老口径（`pos >= 0`）一根都不许留：`0` 是「没摆放」
    !/op\.pos >= 0/.test(recKernel) &&
    !/c\.pos >= 0/.test(hudSrc) &&
    /c\.carrier > 0 && onField\.get\(c\.carrier\) === true/.test(recKernel) &&
    /function recLineupRows\(/.test(hudSrc) &&
    /v-for="row in recLineupRows\(r\)"/.test(hudSrc) &&
    // 三排：布阵 / 未装备（没装上的道具单独一排，在备战区干员上方）/ 备战区
    /key: "idle", label: "未装备"/.test(hudSrc) &&
    /key: "bench", label: "备战区"/.test(hudSrc) &&
    /row\.label/.test(hudSrc) &&
    // 备战区不压暗（用户 2026-12-06：「备战区头像不用压暗」）
    !/\.ia-lineup\.bench/.test(hudSrc) &&
    /c\.pos > 0 \? "上阵" : "备战区"/.test(hudSrc) &&
    /站位没读到/.test(hudSrc),
);

// 用户 2026-12-29：「朝向也要保留。」
check(
  "对局记录保留朝向原值（ADR-0245）：同一张站位表读到就记、随布阵锁定，前端视图透传",
  /pub direction: i32,/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /direction: -1,/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /w::rd_i32\(h, p \+ 0x1C\)/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /c\.direction = \*d;/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /direction\?: number;/.test(read("src", "liveRounds.ts")) &&
    /direction: number;/.test(recKernel) &&
    /direction: c\.direction \?\? -1/.test(recKernel),
);

// 用户 2026-12-06：「历史记录中，玩家自带的棋子好像识别不出来？」
// → 自选（DIY）棋子静态数据里 `charId` 空，靠抓包 `300` 每人 squad 的头两串落到真实干员。
check(
  "自选（DIY）棋子（ADR-0115）：Rust 留住 squad 头两串、只收 `_diy` 那几条",
  /pub diy: Vec<NetSquadUnit>/.test(read("src-tauri", "src", "netsniff.rs")) &&
    /pub struct NetSquadUnit/.test(read("src-tauri", "src", "netsniff.rs")) &&
    /let chess_id = r\.string\(\)\?;\s*\n\s*let char_id = r\.string\(\)\?;/.test(
      read("src-tauri", "src", "netsniff.rs"),
    ) &&
    /chess_id\.contains\("_diy"\) && !char_id\.is_empty\(\)/.test(read("src-tauri", "src", "netsniff.rs")) &&
    /diy\.push\(NetSquadUnit \{ chess_id, char_id \}\)/.test(read("src-tauri", "src", "netsniff.rs")) &&
    /diy,/.test(read("src-tauri", "src", "netsniff.rs")),
);
check(
  "自选（DIY）棋子（ADR-0115）：前端按玩家叠映射、名字查花名册、头像缺了写名字",
  /diy\?: NetSquadUnit\[\]/.test(read("src", "liveRounds.ts")) &&
    // 身份解析（DIY 每玩家映射、花名册名）已由 chessIdentity.ts 接管；行为见「棋子身份…」与
    // 「记录视图：playerViewsOf 走同一份 resolver…」断言（ADR-0211）
    /@error="markAvatarMissing\(g\.op\.charId\)"/.test(hudSrc) &&
    /function unitInitial\(/.test(hudSrc),
);

check(
  "自选（DIY）棋子（ADR-0115）：数据导入能补全量干员头像（只补缺的）",
  /\[string\]\$AvatarsFrom = ""/.test(read("scripts", "fetch_data.ps1")) &&
    /dist\\avatar/.test(read("scripts", "fetch_data.ps1")) &&
    /if \(Test-Path \$target\) \{ continue \}/.test(read("scripts", "fetch_data.ps1")),
);
check(
  "scene.json 的 diy：采集端按 NetScene 序列化（含 diy），老版本缺这一格也解得出",
  /#\[serde\(default\)\]\s*pub diy: Vec<NetSquadUnit>/.test(read("src-tauri", "src", "netsniff.rs")) &&
    /diy,/.test(read("src-tauri", "src", "netsniff.rs")),
);

// SFC 必须真的编得过：`v-else` 少了配对的 `v-if` 这类错 vue-tsc 报不出来，Vite 只会在 dev server
// 里回一张错误遮罩 —— 跑着的窗口留着旧 DOM，看着就像「改了没生效」。
const vueFiles = [];
(function walk(dir) {
  for (const e of fs.readdirSync(join(ROOT, dir), { withFileTypes: true })) {
    const rel = `${dir}/${e.name}`;
    if (e.isDirectory()) walk(rel);
    else if (e.name.endsWith(".vue")) vueFiles.push(rel);
  }
})("src");
const { parse: parseSfc, compileTemplate } = await import("vue/compiler-sfc");
const badSfc = [];
for (const rel of vueFiles) {
  const { descriptor, errors } = parseSfc(read(...rel.split("/")), { filename: rel });
  if (errors.length) {
    badSfc.push(`${rel}: ${errors[0].message}`);
    continue;
  }
  if (!descriptor.template) continue;
  const out = compileTemplate({ source: descriptor.template.content, filename: rel, id: rel });
  if (out.errors.length) badSfc.push(`${rel}: ${out.errors[0].message ?? out.errors[0]}`);
}
check(`每个 .vue 都编得过（${vueFiles.length} 个）`, badSfc.length === 0, badSfc.slice(0, 3).join(" | "));

// 首领回合的干员输出（ADR-0116）：数据源是游戏自己的 `bossDamageList`
const mem = read("src-tauri", "src", "memrounds.rs");
check(
  "首领输出（ADR-0116）：Rust 读 battleStatus+0x48 的 bossDamageList，每项 玩家/棋子/伤害",
  /fn read_boss_damage/.test(mem) &&
    /model \+ 0x48/.test(mem) &&
    /AutoChessBossDamageDataItemModel/.test(mem) &&
    /boss_damage: Vec<LiveBossDamageRow>/.test(mem) &&
    /pub boss_hp: i32/.test(mem),
);
check(
  "首领输出（ADR-0116）：榜单按回合留最后一拍，每位玩家比例另存，并落进 Records",
  /fn absorb_boss_damage/.test(mem) &&
    /boss_damage: std::collections::BTreeMap<i32, Vec<\(i32, i32, i64\)>>/.test(mem) &&
    /boss_players: std::collections::BTreeMap<\(i32, i32\), \(f64, i64\)>/.test(mem) &&
    /pub boss_damage: Vec<RecBossDamage>/.test(mem) &&
    /pub boss_players: Vec<RecBossPlayerDamage>/.test(mem) &&
    /boss_damage,\s*boss_hp,\s*boss_hits,\s*boss_players,/.test(mem),
);
check(
  "首领输出（ADR-0116）：实况窗一块 + 对局记录每回合一段 + 前端类型",
  /class="hud-output ia-section"/.test(hudSrc) &&
    /bd-sub/.test(hudSrc) &&
    /const bossDmgRows = computed/.test(hudSrc) &&
    /const bossRoundViews = computed/.test(hudSrc) &&
    /class="rec-boss"/.test(hudSrc) &&
    /bossDamage\?: LiveBossDamageRow\[\]/.test(read("src", "liveRounds.ts")) &&
    /bossPlayers\?: RecBossPlayerDamage\[\]/.test(read("src", "liveRounds.ts")),
);
check(
  "首领输出（ADR-0116）：每位玩家那份从 `ScenePlayerData.bossDamageRatio@0x54` 读",
  /fn read_boss_players/.test(mem) &&
    /center \+ 0xF8/.test(mem) &&
    /bossDamageRatio@0x54/.test(mem),
);
check(
  "布阵以进入战斗后的那一拍为准（ADR-0117）：战斗拍锁定 + poll 传阶段",
  /board_locked: std::collections::BTreeSet<\(i32, i32\)>/.test(mem) &&
    /fn absorb_at\(/.test(mem) &&
    /matches!\(state, 4 \| 5 \| 6 \| 100 \| 104\)/.test(mem) &&
    /b\.absorb_at\(/.test(mem) &&
    /status\.as_ref\(\)\.map\(\|s\| s\.state\)/.test(mem),
);
check(
  "服务端状态缺失也要重扫 + poll 心跳 / panic 兜底（ADR-0118）",
  /if c\.status_addr\.is_none\(\) \{/.test(mem) &&
    /\[poll\] state=/.test(mem) &&
    /catch_unwind\(std::panic::AssertUnwindSafe/.test(mem) &&
    /\[poll\] panic/.test(mem),
);
check(
  "自己选的悬赏卡读不到回合时不提前收（ADR-0118）",
  /bountyRoundNow === 0 && !!live\?\.scene/.test(hudSrc),
);
check(
  "找不到 DataCenter 时按类名兜底（ADR-0119）：锚点多偏移 + 类名实例 + 沿用上一轮",
  /const MODE_OFFS: \[usize; 6\] = \[0x50, 0x48, 0x58, 0x60, 0x40, 0x68\]/.test(mem) &&
    /fn find_center_by_class\(/.test(mem) &&
    /find_center_by_class\(handle, all, anchor\)/.test(mem) &&
    /prev_center\?/.test(mem),
);
check(
  "覆盖层机位改为截图采集（ADR-0124）：标定 / 微调面板已删除，快捷键 + 按钮存图存状态",
  // 标定 / 微调那一套必须真的没了
  !/function startOverlayCalib/.test(hudSrc) &&
    !/function startOverlayTune/.test(hudSrc) &&
    !/showCalibOverlay/.test(read("src", "api.ts")) &&
    !/pub fn show_calib_overlay/.test(overlayRs) &&
    !/fn save_overlay_homography_by_phase/.test(read("src-tauri/src", "lib.rs")) &&
    !/mode === "calib"/.test(read("src/components", "StageOverlay.vue")) &&
    // 截图：热键 + 按钮 + Rust 落盘（PNG + 同名 JSON）
    /HOTKEY_SHOT_ID/.test(hudRs) &&
    /shot-request/.test(hudRs) &&
    /async function takeShot/.test(hudSrc) &&
    /api\.overlayShot\(meta\)/.test(hudSrc) &&
    /overlayShot: \(meta: unknown\)/.test(read("src", "api.ts")) &&
    /pub fn overlay_shot/.test(read("src-tauri/src", "shot.rs")) &&
    /shot-\{stamp\}\.png/.test(read("src-tauri/src", "shot.rs")) &&
    /shot-\{stamp\}\.json/.test(read("src-tauri/src", "shot.rs")) &&
    /shot::overlay_shot/.test(read("src-tauri/src", "lib.rs")),
);
check(
  "历史首领标签可点进详情 + 详情页「卫戍数据」区（ADR-0121）",
  /function garrisonOf\(/.test(hudSrc) &&
    /const histBossEnemyId = computed/.test(hudSrc) &&
    /const histHiddenEnemyId = computed/.test(hudSrc) &&
    /rdh-fact-btn/.test(hudSrc) &&
    /@click="histBossEnemyId && openDetail\(histBossEnemyId, 'dex'\)"/.test(hudSrc) &&
    /:garrison="garrisonOf\(detail\.id\)"/.test(hudSrc) &&
    /卫戍数据/.test(read("src/components", "EnemySheet.vue")) &&
    /const garrisonTiers = computed/.test(read("src/components", "EnemySheet.vue")) &&
    /MULTI_MODE_TIERS/.test(hudSrc) &&
    /export interface GarrisonInfo/.test(read("src", "types.ts")),
);
check(
  "敌人页列表保留首领分组（ADR-0122）：最终领袖 / 隐秘核心",
  /const infoEnemySections = computed/.test(hudSrc) &&
    /class="ia-group-h"/.test(hudSrc) &&
    /v-for="sec in infoEnemySections"/.test(hudSrc) &&
    /\.ia-group-h \{/.test(hudSrc) &&
    /typeShort: o\.short/.test(hudSrc) &&
    /e\.typeShort \|\| "特训敌人"/.test(hudSrc) &&
    /\{\{ infoEnemyTiles\.length \}\} 种敌人/.test(hudSrc),
);
// ── 棋子身份（ADR-0211）：静态表 + 每玩家 DIY 的 resolver；行为断言直接 import 纯内核 ──
{
  const { createChessResolver } = chessIdentityKernel;
  const { playerViewsOf } = hudRecordsKernel;
  const charChesses = [
    {
      chessId: "chess_char_1_20_a",
      identifier: 100,
      tier: 1,
      isGolden: false,
      charId: "char_1",
      charName: "甲",
    },
    {
      chessId: "chess_char_1_20_b",
      identifier: 101,
      tier: 2,
      isGolden: true,
      charId: "char_1",
      charName: "甲",
    },
    {
      chessId: "chess_char_5_diy2_a",
      identifier: 300,
      tier: 5,
      isGolden: false,
      charId: null,
      charName: null,
    },
    {
      chessId: "chess_char_5_diy2_b",
      identifier: 301,
      tier: 5,
      isGolden: true,
      charId: null,
      charName: null,
    },
    // 映射到花名册里没有的干员：显示名回退到棋子名
    {
      chessId: "chess_char_5_diy3_a",
      identifier: 600,
      tier: 5,
      isGolden: false,
      charId: null,
      charName: null,
    },
  ];
  const trapChesses = [
    {
      chessId: "chess_item_3_04_e_b",
      identifier: 900,
      tier: 3,
      isGolden: false,
      charId: null,
      charName: "道具甲",
    },
  ];
  const operators = [
    { id: "char_1", name: "花名册甲" },
    { id: "char_2", name: "乙" },
    { id: "char_1035_wisdel", name: "维什戴尔" },
  ];
  const players = [
    { index: 1, diy: [{ chessId: "chess_char_5_diy2_a", charId: "char_1035_wisdel" }] },
    { index: 2, diy: [{ chessId: "chess_char_5_diy2_a", charId: "char_2" }] },
    // 普通棋子也挂一条 DIY：静态 charId 有值，必须以静态为准
    { index: 4, diy: [{ chessId: "chess_char_1_20_a", charId: "char_2" }] },
    { index: 5, diy: [{ chessId: "chess_char_5_diy3_a", charId: "char_missing" }] },
  ];
  const resolver = createChessResolver({ charChesses, trapChesses, operators, players });

  const normal = resolver.chessById("chess_char_1_20_a", 1);
  const normalB = resolver.chessById("chess_char_1_20_b", 1);
  const item = resolver.chessById("chess_item_3_04_e_b", 1);
  const unknown = resolver.chessById("chess_nope", 1);
  const identA = resolver.chessByIdent(100, 1);
  const identB = resolver.chessByIdent(101, 1);
  const identUnknown = resolver.chessByIdent(999, 1);
  check(
    "棋子身份：静态棋子 / 道具 / 名字优先级 / 未知回退 / 数字 ident（ADR-0211 / ADR-0115）",
    normal.charId === "char_1" &&
      normal.name === "甲" &&
      normal.tier === 1 &&
      normal.item === false &&
      normal.golden === false &&
      normalB.charId === "char_1" &&
      normalB.tier === 2 &&
      normalB.golden === true &&
      item.charId === null &&
      item.name === "道具甲" &&
      item.tier === 3 &&
      item.item === true &&
      unknown.charId === null &&
      unknown.name === "chess_nope" &&
      unknown.tier === 0 &&
      unknown.item === false &&
      unknown.golden === false &&
      identA.charId === "char_1" &&
      identA.name === "甲" &&
      identA.golden === false &&
      identA.tier === 1 &&
      identB.charId === "char_1" &&
      identB.golden === true &&
      identB.tier === 2 &&
      identUnknown.charId === null &&
      identUnknown.name === "#999" &&
      identUnknown.golden === false &&
      identUnknown.tier === 0 &&
      // 棋子表里的名字覆盖花名册（与旧 charNameById 同优先级）
      resolver.charName("char_1") === "甲" &&
      resolver.charName("char_2") === "乙" &&
      resolver.charName("nope") === null,
  );

  const p1a = resolver.chessById("chess_char_5_diy2_a", 1);
  const p1b = resolver.chessById("chess_char_5_diy2_b", 1);
  const p1base = resolver.chessById("chess_char_5_diy2", 1);
  const p2b = resolver.chessById("chess_char_5_diy2_b", 2);
  const p3b = resolver.chessById("chess_char_5_diy2_b", 3);
  const staticWins = resolver.chessById("chess_char_1_20_a", 4);
  const identDiy = resolver.chessByIdent(301, 1);
  const identDiy2 = resolver.chessByIdent(301, 2);
  const noName = resolver.chessById("chess_char_5_diy3_a", 5);
  check(
    "棋子身份：每玩家 DIY 归一（_a squad ↔ _b 板 ↔ 无后缀），静态 charId 优先，名字回退到棋子名（ADR-0115 / ADR-0204 §13）",
    p1a.charId === "char_1035_wisdel" &&
      p1a.name === "维什戴尔" &&
      p1a.tier === 5 &&
      p1a.golden === false &&
      p1b.charId === "char_1035_wisdel" &&
      p1b.golden === true &&
      p1base.charId === "char_1035_wisdel" &&
      p2b.charId === "char_2" &&
      p2b.name === "乙" &&
      p3b.charId === null &&
      p3b.name === "chess_char_5_diy2_b" &&
      staticWins.charId === "char_1" &&
      identDiy.charId === "char_1035_wisdel" &&
      identDiy.name === "维什戴尔" &&
      identDiy.golden === true &&
      identDiy.tier === 5 &&
      identDiy2.charId === "char_2" &&
      identDiy2.name === "乙" &&
      noName.charId === "char_missing" &&
      noName.name === "chess_char_5_diy3_a" &&
      resolver.charName("char_missing") === null,
  );

  // 记录视图：playerViewsOf 走同一份 resolver（DIY 按玩家、道具 carrier 名、未知 id 回退）
  const records = {
    selfIndex: 1,
    players: [
      {
        index: 1,
        name: "P1",
        band: null,
        hp: 20,
        shopLv: 2,
        chess: [],
        bonds: [],
        escaped: [],
        rounds: [
          {
            round: 14,
            chess: [
              { id: "chess_char_1_20_a", pos: 1, direction: 2, posKnown: true, kind: 0, inst: 11 },
              { id: "chess_char_5_diy2_b", pos: 1, posKnown: true, kind: 0, inst: 12 },
              {
                id: "chess_item_3_04_e_b",
                pos: -1,
                direction: 3,
                posKnown: true,
                kind: 1,
                inst: 13,
                carrier: 11,
                carrierId: "chess_char_1_20_a",
              },
              { id: "chess_nope", pos: 1, posKnown: true, kind: 0, inst: 14 },
            ],
            bonds: [],
          },
        ],
      },
      {
        index: 2,
        name: "P2",
        band: null,
        hp: 20,
        shopLv: 2,
        chess: [],
        bonds: [],
        escaped: [],
        rounds: [
          {
            round: 14,
            chess: [{ id: "chess_char_5_diy2_b", pos: 1, posKnown: true, kind: 0, inst: 22 }],
            bonds: [],
          },
        ],
      },
    ],
  };
  const look = {
    bond: () => null,
    bondIdent: () => null,
    band: () => null,
    bandByEffect: () => null,
    enemy: (id) => id,
    bondsOfChess: () => [],
  };
  const views = playerViewsOf(records, resolver, look, 1);
  const p1 = views.find((v) => v.index === 1);
  const p2 = views.find((v) => v.index === 2);
  const p1chess = p1?.rounds[0]?.chess ?? [];
  const diy1 = p1chess.find((c) => c.id === "chess_char_5_diy2_b");
  const normal1 = p1chess.find((c) => c.id === "chess_char_1_20_a");
  const item1 = p1chess.find((c) => c.id === "chess_item_3_04_e_b");
  const unknown1 = p1chess.find((c) => c.id === "chess_nope");
  const diy2 = p2?.rounds[0]?.chess.find((c) => c.id === "chess_char_5_diy2_b");
  check(
    "记录视图：playerViewsOf 走同一份 resolver（DIY 按玩家、道具 carrier 名、未知 id 回退）（ADR-0115 / ADR-0211）",
    views.length === 2 &&
      p1?.self === true &&
      normal1?.name === "甲" &&
      normal1?.charId === "char_1" &&
      normal1?.tier === 1 &&
      diy1?.name === "维什戴尔" &&
      diy1?.charId === "char_1035_wisdel" &&
      diy1?.tier === 5 &&
      diy1?.golden === true &&
      diy1?.item === false &&
      item1?.item === true &&
      item1?.name === "道具甲" &&
      item1?.carrierName === "甲" &&
      unknown1?.name === "chess_nope" &&
      unknown1?.charId === null &&
      diy2?.name === "乙" &&
      diy2?.charId === "char_2",
  );
  check(
    "记录视图：朝向原值原样透传，老存档缺这一格按 -1（ADR-0245）",
    normal1?.direction === 2 &&
      item1?.direction === 3 &&
      unknown1?.direction === -1 &&
      diy1?.direction === -1,
  );
}

// ── 一次性道具使用（ADR-0225）：记录视图只留消耗型、只给目标干员 4 个道具、只挂本人卡 ──
{
  const { playerViewsOf } = hudRecordsKernel;
  const { createChessResolver } = chessIdentityKernel;
  const itemResolver = createChessResolver({
    charChesses: [
      {
        chessId: "chess_char_1_20_a",
        identifier: 100,
        tier: 1,
        isGolden: false,
        charId: "char_1",
        charName: "甲",
      },
    ],
    trapChesses: [
      {
        chessId: "chess_item_5_04_e_a",
        identifier: 900,
        tier: 5,
        isGolden: false,
        charId: "trap_proj",
        charName: "博士投影",
        itemType: "EQUIP",
        trapDuration: 0,
      },
      {
        chessId: "chess_item_1_03_e_a",
        identifier: 901,
        tier: 1,
        isGolden: false,
        charId: "trap_coin",
        charName: "盟约之币",
        itemType: "EQUIP",
        trapDuration: 0,
      },
      {
        chessId: "chess_item_1_01_e_a",
        identifier: 902,
        tier: 1,
        isGolden: false,
        charId: "trap_hammer",
        charName: "维式重锤",
        itemType: "EQUIP",
        trapDuration: -1,
      },
      {
        chessId: "chess_item_2_07_e_a",
        identifier: 903,
        tier: 2,
        isGolden: false,
        charId: "trap_doll",
        charName: "见钱眼开玩偶",
        itemType: "EQUIP",
        trapDuration: 0,
      },
      {
        chessId: "chess_item_3_11_e_a",
        identifier: 904,
        tier: 3,
        isGolden: false,
        charId: "trap_savings",
        charName: "驮兽储蓄罐",
        itemType: "EQUIP",
        trapDuration: 0,
      },
    ],
    operators: [],
    players: [],
  });
  const player = (index) => ({
    index,
    name: `P${index}`,
    band: null,
    hp: 20,
    shopLv: 1,
    chess: [],
    bonds: [],
    rounds: [],
    escaped: [],
    selfLeaks: [],
  });
  const itemRecords = {
    selfIndex: 1,
    players: [player(1), player(2)],
    itemUses: [
      { round: 12, item: "chess_item_5_04_e_a", target: "chess_char_1_20_a" },
      { round: 13, item: "chess_item_1_03_e_a", target: "chess_char_1_20_a" },
      { round: 14, item: "chess_item_1_01_e_a", target: "chess_char_1_20_a" },
      { round: 15, item: "chess_item_2_07_e_a", target: "chess_char_1_20_a" },
      {
        round: 16,
        item: "chess_item_3_11_e_a",
        target: "chess_char_1_20_a",
        coinBefore: 11,
        coinAfter: 16,
      },
      {
        round: 17,
        item: "chess_item_3_11_e_a",
        target: "",
        coinBefore: 10,
        coinAfter: 8,
      },
      {
        round: 18,
        item: "chess_item_3_11_e_a",
        target: "",
        coinBefore: 3,
        coinAfter: 10,
      },
      { round: 19, item: "chess_item_3_11_e_a", target: "" },
    ],
  };
  const look = {
    bond: () => null,
    bondIdent: () => null,
    band: () => null,
    bandByEffect: () => null,
    enemy: (id) => id,
    bondsOfChess: () => [],
  };
  const views = playerViewsOf(itemRecords, itemResolver, look, 1);
  const self = views.find((v) => v.index === 1);
  const other = views.find((v) => v.index === 2);
  const oldViews = playerViewsOf({ ...itemRecords, itemUses: undefined }, itemResolver, look, 1);
  const uses = self?.itemUses ?? [];
  check(
    "一次性道具使用（ADR-0225）：只留消耗型、只有本人卡、4 个道具带目标、驮兽金币 1~6、老存档 undefined",
    itemResolver.chessById("chess_item_5_04_e_a", 1).consume === true &&
      itemResolver.chessById("chess_item_1_03_e_a", 1).consume === true &&
      itemResolver.chessById("chess_item_1_01_e_a", 1).consume === false &&
      itemResolver.chessById("chess_char_1_20_a", 1).consume === false &&
      uses.length === 7 &&
      uses[0]?.round === 12 &&
      uses[0]?.name === "博士投影" &&
      uses[0]?.targetName === "甲" &&
      uses[0]?.icon === "trap_proj" &&
      uses[0]?.coinGain === undefined &&
      uses[1]?.round === 13 &&
      uses[1]?.name === "盟约之币" &&
      uses[1]?.targetName === null &&
      uses[2]?.round === 15 &&
      uses[2]?.name === "见钱眼开玩偶" &&
      uses[2]?.targetName === null &&
      uses[3]?.round === 16 &&
      uses[3]?.name === "驮兽储蓄罐" &&
      uses[3]?.coinGain === 5 &&
      uses[4]?.round === 17 &&
      uses[4]?.coinGain === null &&
      uses[5]?.round === 18 &&
      uses[5]?.coinGain === null &&
      uses[6]?.round === 19 &&
      uses[6]?.coinGain === null &&
      other?.itemUses === undefined &&
      oldViews.find((v) => v.index === 1)?.itemUses === undefined,
  );
  // 摆放：自己那张卡里，`一次性道具` 紧跟在漏怪明细下方、在机变选择上方（用户 2026-12-18）
  const hudSrc = read("src", "components", "HudApp.vue");
  const leakAt = hudSrc.indexOf("漏怪回合数: {{ p.leakRounds }}");
  const itemAt = hudSrc.indexOf('<span class="rec-leaks-h">一次性道具</span>');
  const pickAt = hudSrc.indexOf('<span class="rec-leaks-h">机变选择</span>');
  check(
    "一次性道具块在自己卡的漏怪明细下方（ADR-0225）",
    leakAt > 0 &&
      itemAt > leakAt &&
      pickAt > itemAt &&
      /<div v-if="p\.self" class="rec-leaks">[\s\S]{0,600}一次性道具/.test(hudSrc),
  );

  // ── 商店流水（ADR-0232）：每次刷新挂本身卡、数字 ident 含道具、买标、旧存档 undefined ──
  const shopRecords = {
    ...itemRecords,
    shopRefreshes: [
      {
        round: 5,
        seq: 4,
        level: 3,
        coin: 6,
        upgradePrice: 8,
        refreshPrice: 1,
        goodsType: 0,
        freeRefreshCnt: 1,
        specialRefresh: false,
        goods: [
          { slot: 0, chess: 100, price: 2, frozen: false },
          { slot: 1, chess: 900, price: 1, frozen: true },
        ],
      },
    ],
    shopBuys: [{ round: 5, seq: 4, slot: 0, isSpecial: false, chess: 100, price: 2 }],
    shopSells: [{ round: 5, seq: 4, inst: 55, chess: 100, price: 1 }],
  };
  const shopViews = playerViewsOf(shopRecords, itemResolver, look, 1);
  const shopSelf = shopViews.find((v) => v.index === 1);
  const shopOther = shopViews.find((v) => v.index === 2);
  const shopOld = playerViewsOf(itemRecords, itemResolver, look, 1).find((v) => v.index === 1);
  const shopEmpty = playerViewsOf(
    { ...itemRecords, shopRefreshes: [], shopBuys: [], shopSells: [] },
    itemResolver,
    look,
    1,
  ).find((v) => v.index === 1);
  const sv = shopSelf?.shop;
  const sgItem = sv?.refreshes[0]?.goods[0];
  const sgChar = sv?.refreshes[0]?.goods[1];
  const identTrap = itemResolver.chessByIdent(900, 1);
  const identChar = itemResolver.chessByIdent(100, 1);
  check(
    "商店流水（ADR-0232）：刷新整版货物 / 数字 ident 含干员与道具 / 装备排前 / 买标 / 卖出 / 只有本人、老存档 undefined",
    sv?.refreshes.length === 1 &&
      sv?.refreshes[0]?.round === 5 &&
      sv?.refreshes[0]?.seq === 4 &&
      sv?.refreshes[0]?.level === 3 &&
      sv?.refreshes[0]?.upgradePrice === 8 &&
      sv?.refreshes[0]?.goods.length === 2 &&
      sgItem?.name === "博士投影" &&
      sgItem?.item === true &&
      sgItem?.tier === 5 &&
      sgItem?.frozen === true &&
      sgItem?.bought === false &&
      sgChar?.name === "甲" &&
      sgChar?.charId === "char_1" &&
      sgChar?.tier === 1 &&
      sgChar?.item === false &&
      sgChar?.bought === true &&
      sgChar?.price === 2 &&
      identTrap.name === "博士投影" &&
      identTrap.item === true &&
      identChar.name === "甲" &&
      identChar.item === false &&
      sv?.buys[0]?.name === "甲" &&
      sv?.buys[0]?.price === 2 &&
      sv?.buys[0]?.slot === 0 &&
      sv?.sells[0]?.name === "甲" &&
      sv?.sells[0]?.inst === 55 &&
      sv?.sells[0]?.price === 1 &&
      shopOther?.shop === undefined &&
      shopOld?.shop === undefined &&
      shopEmpty?.shop?.refreshes.length === 0 &&
      shopEmpty?.shop?.buys.length === 0 &&
      shopEmpty?.shop?.sells.length === 0,
  );
  // 摆放：`商店` 在 `一次性道具` 之后、`机变选择` 之前（ADR-0232）
  const shopAt = hudSrc.indexOf('class="rec-leaks rec-shop"');
  check(
    "商店流水块在本人卡的一次性道具之后、机变选择之前（ADR-0232）",
    shopAt > itemAt && pickAt > shopAt && /<div v-if="p\.self" class="rec-leaks rec-shop">/.test(hudSrc),
  );
  // 用户 2026-12-20 的展示整理（ADR-0233）：买入列表删掉 / 卖出独立 / 四段可折叠 / 序号不被压。
  const sellAt = hudSrc.indexOf('class="rec-leaks rec-sells"');
  const foldKinds = ["escapes", "items", "shop", "sells"];
  check(
    "卖出从商店块里拆成独立一节，在机变选择之前（ADR-0233）",
    sellAt > shopAt &&
      pickAt > sellAt &&
      /<div v-if="p\.self && p\.shop && p\.shop\.sells\.length" class="rec-leaks rec-sells">/.test(hudSrc) &&
      !hudSrc.includes("p.shop.buys") &&
      !hudSrc.includes("shop-b-"),
  );
  check(
    "对局记录的漏怪 / 一次性道具 / 商店 / 卖出都是可折叠子段（ADR-0233）",
    foldKinds.every(
      (k) =>
        hudSrc.includes(`recSectionOpen(p.index, '${k}')`) &&
        hudSrc.includes(`recSectionToggle(p.index, '${k}')`) &&
        hudSrc.includes(`:aria-expanded="recSectionOpen(p.index, '${k}')"`),
    ) &&
      /watch\(recResetKey,\s*\(\)\s*=>\s*\{\s*recSectionFolded\.value = \{\};\s*\}\)/.test(hudSrc),
  );
  check(
    "商店号码不沿用 24px 定宽（`.rec-shop-seq` 宽度自适应、两处都用）且买标为「买」（ADR-0233）",
    /\.rec-shop-seq\s*\{\s*width:\s*auto;\s*white-space:\s*nowrap;\s*\}/.test(hudSrc) &&
      (hudSrc.match(/class="rec-r rec-shop-seq"/g) ?? []).length >= 2 &&
      hudSrc.includes('<span v-if="g.bought" class="rec-shop-tag bought">买</span>') &&
      !hudSrc.includes("已买"),
  );
}

// ── OBS 浏览器源（ADR-0226）：趣味数据口径 + 接线 ──
{
  const {
    coinItemIdsOf,
    coinAverageOf,
    coinSamplesOfRecords,
    matchCoverLeakOf,
    liveBoardVisibleOf,
  } = obsFunKernel;
  const chessFile = {
    trapChesses: [
      { chessId: "chess_item_3_11_e_a", charName: "驮兽储蓄罐" },
      { chessId: "chess_item_3_11_e_b", charName: "驮兽储蓄罐" },
      { chessId: "chess_item_3_11_x", charName: "别的道具" },
    ],
  };
  const ids = coinItemIdsOf(chessFile);
  const samples = [
    { item: "chess_item_3_11_e_a", gain: 5 },
    { item: "chess_item_3_11_e_b", gain: 1 },
    { item: "chess_item_3_11_e_a", gain: 0 },
    { item: "chess_item_3_11_e_a", gain: 7 },
    { item: "chess_item_3_11_x", gain: 6 },
  ];
  const coin = coinAverageOf(samples, ids);
  check(
    "OBS 驮兽储蓄罐平均金币收益（ADR-0226）：按名字认 id，只算 1~6，按次平均并带次数",
    ids.size === 2 &&
      ids.has("chess_item_3_11_e_a") &&
      ids.has("chess_item_3_11_e_b") &&
      coin?.count === 2 &&
      coin?.total === 6 &&
      coin?.avg === 3 &&
      coinAverageOf([], ids) === null &&
      coinAverageOf([{ item: "chess_item_3_11_e_a", gain: 8 }], ids) === null,
  );
  const liveCoinSamples = coinSamplesOfRecords({
    itemUses: [
      { item: "chess_item_3_11_e_a", coinBefore: 4, coinAfter: 7 },
      { item: "chess_item_3_11_e_b", coinBefore: null, coinAfter: 3 },
      { item: "chess_item_3_11_e_b" },
      { item: "chess_item_3_11_e_b", coinBefore: 2, coinAfter: 8 },
    ],
  });
  const liveCoinAvg = coinAverageOf([...samples, ...liveCoinSamples], ids);
  check(
    "OBS 驮兽储蓄罐：本局已确认的 coinBefore/After 也先进平均（缺一半不算）",
    liveCoinSamples.length === 2 &&
      liveCoinSamples[0].gain === 3 &&
      liveCoinSamples[1].gain === 6 &&
      liveCoinAvg?.count === 4 &&
      liveCoinAvg?.total === 15 &&
      liveCoinAvg?.avg === 3.75,
  );

  const p = (index, name, extra = {}) => ({
    index,
    name,
    band: null,
    hp: 20,
    shopLv: 1,
    chess: [],
    bonds: [],
    rounds: [{ round: 1, chess: [], bonds: [] }],
    escaped: [],
    selfLeaks: [],
    ...extra,
  });
  const records = {
    selfIndex: 1,
    players: [
      p(1, "甲"),
      p(2, "乙", {
        rounds: [
          { round: 1, chess: [], bonds: [] },
          { round: 2, chess: [], bonds: [] },
        ],
        escaped: [{ round: 2, owner: 2, enemy: "enemy_x", token: false }],
      }),
    ],
    helpBattles: [
      {
        round: 1,
        pool: 5,
        escaped: 1,
        kills: [
          { player: 1, count: 2 },
          { player: 2, count: 1 },
        ],
      },
    ],
  };
  const coverLeak = matchCoverLeakOf(records, 1);
  const selfRow = coverLeak?.players.find((x) => x.self);
  const otherRow = coverLeak?.players.find((x) => !x.self);
  check(
    "OBS 本局兜漏（ADR-0226）：兜=每回合实际兜之和、漏=leakShown、合计；自己昵称、别人 P#",
    coverLeak?.players.length === 2 &&
      selfRow?.label === "甲" &&
      selfRow?.cover === 2 &&
      selfRow?.leaks === 0 &&
      otherRow?.index === 2 &&
      otherRow?.label === "P2" &&
      otherRow?.cover === 1 &&
      otherRow?.leaks === 1 &&
      coverLeak?.coverTotal === 3 &&
      coverLeak?.leaksTotal === 1 &&
      coverLeak?.leaksTop === false,
  );
  const noCover = matchCoverLeakOf({ ...records, helpBattles: undefined }, 1);
  check(
    "OBS 本局兜漏：没有 helpBattles 时兜为 null（不拿 0 冒充），漏照算",
    noCover?.players.every((x) => x.cover === null) === true &&
      noCover?.coverTotal === null &&
      noCover?.leaksTotal === 1 &&
      matchCoverLeakOf(null) === null &&
      matchCoverLeakOf({ selfIndex: 1, players: [] }) === null,
  );
  const topRecord = {
    selfIndex: 1,
    players: [
      p(1, "甲", {
        rounds: [{ round: 1, chess: [], bonds: [], hpStart: 20, hpEnd: 10 }],
      }),
    ],
  };
  const top = matchCoverLeakOf(topRecord, 1);
  check(
    "OBS 本局兜漏：按掉血补足且封顶回合标下界（+）",
    top?.players[0]?.leaks === 10 && top?.players[0]?.leakTop === true && top?.leaksTop === true,
  );
  check(
    "OBS 看板空闲时隐藏（ADR-0226）：没对局 / 没身份就不显示六张卡",
    liveBoardVisibleOf(null, null) === false &&
      liveBoardVisibleOf({ phase: "idle" }, null) === false &&
      liveBoardVisibleOf({ phase: "live", status: { round: 1 } }, null) === true &&
      liveBoardVisibleOf(null, { round: 1, bossId: "boss_1", battlefieldNo: null, enemyTypes: [], bannedBonds: [], bountyKeys: [] }) === true,
  );

  const obsHtml = read("obs.html");
  const vite = read("vite.config.ts");
  const runtimeSrc = read("src", "runtime.ts");
  const bridgeSrc = read("src", "obs", "bridge.ts");
  const obsFunSrc = read("src", "obs", "ObsFun.vue");
  const obsAppSrc = read("src", "obs", "ObsApp.vue");
  const liveControlSrc = read("src", "obs", "liveControl.ts");
  const libSrc = read("src-tauri", "src", "lib.rs");
  const obsRs = read("src-tauri", "src", "obs.rs");
  const hudSrc = read("src", "components", "HudApp.vue");
  const apiSrc = read("src", "api.ts");
  check(
    "OBS 浏览器源接线（ADR-0226）：独立入口 / 多页构建 / 运行期分流 / 命令与设置页",
    obsHtml.includes("__SPH_OBS__") &&
      /src="\/src\/obs\/main\.ts"/.test(obsHtml) &&
      vite.includes("./obs.html") &&
      runtimeSrc.includes("__SPH_OBS__") &&
      runtimeSrc.includes("./obs/bridge") &&
      bridgeSrc.includes("/api/state") &&
      bridgeSrc.includes("/api/events") &&
      bridgeSrc.includes("rounds_state") &&
      bridgeSrc.includes("net_state") &&
      !bridgeSrc.includes("save_live_layout") &&
      obsFunSrc.includes("coinAverageOf") &&
      obsFunSrc.includes("matchCoverLeakOf"),
  );
  check(
    "Vite watcher 不监听 .dev 草稿目录（草稿文件 EBUSY 会带崩 dev server，debug HUD 的图标跟着断）",
    /ignored:\s*\[[^\]]*"\*\*\/\.dev\/\*\*"/.test(vite),
  );
  check(
    "OBS 服务只监听回环、只读、默认关闭（ADR-0226）",
    obsRs.includes("Ipv4Addr::LOCALHOST") &&
      obsRs.includes("host_allowed") &&
      obsRs.includes("/api/state") &&
      obsRs.includes("/api/events") &&
      obsRs.includes("fn obs_set") &&
      obsRs.includes("obs_port_ok") &&
      obsRs.includes("Method::GET") &&
      obsRs.includes("sanitize_net_value") &&
      libSrc.includes("keep_obs") &&
      libSrc.includes("obs::obs_status") &&
      libSrc.includes("obs::obs_set") &&
      libSrc.includes("app.manage(obs::ObsManager::default())") &&
      libSrc.includes("obs::apply(app.handle())") &&
      apiSrc.includes("obsStatus") &&
      apiSrc.includes("setObs") &&
      read("src-tauri", "src", "config.rs").includes("obs_enabled: false") &&
      read("src-tauri", "src", "config.rs").includes("OBS_PORT_DEFAULT: u16 = 17310"),
  );
  const obsCss = read("src", "obs", "obs.css");
  check(
    "OBS 直播源按约 300px 宽单列 + 四维一行（ADR-0227）：出怪 / 悬赏 / 首领卡、作用域只在 .obs-live",
    obsCss.includes("grid-template-columns: minmax(0, 1fr) !important") &&
      obsCss.includes("grid-template-columns: repeat(4, minmax(0, 1fr)) !important") &&
      obsCss.includes(".obs-live .st-bosses") &&
      obsCss.includes("flex-direction: column") &&
      obsCss.includes(".obs-live .st-name") &&
      !/^\s*\.st-cards\s*\{/m.test(obsCss),
  );
  check(
    "OBS 直播源 340 宽整体放大、盟约一行最多 6 个（ADR-0229）：6 列均分、末行右侧留空不拉伸 + 窄宽兜底，只作用 OBS 页",
    obsCss.includes(".obs-live .bond-items") &&
      obsCss.includes("grid-template-columns: repeat(6, minmax(0, 1fr))") &&
      !obsCss.includes("flex: 1 0 calc(") &&
      obsCss.includes("@media (max-width: 319px)") &&
      !/^\s*\.bond-items\s*\{/m.test(obsCss) &&
      !/^\s*\.bond\s*\{/m.test(obsCss),
  );
  const adr0230 = read("docs/adr", "0230-obs-output-dual-damage-dps.md");
  check(
    "OBS 输出卡同格并排 总伤|DPS/s，切换按钮只在桌面（ADR-0230）：首领回合双值",
    hudSrc.includes("function obsOutputDual(damage: number, dps: number): string {") &&
      hudSrc.includes("function liveOutputDmgText(r: { damage: number; dps: number }): string {") &&
      hudSrc.includes("return obsOutputDual(r.damage, r.dps);") &&
      hudSrc.includes('<span v-if="!IS_OBS" class="st-seg">') &&
      /<b class="bd-dmg">\{\{ liveOutputDmgText\(r\) \}\}<\/b>/.test(hudSrc) &&
      hudSrc.includes("对领袖合计 {{ obsOutputDual(liveOutputTotal, liveOutputTotalDps) }}") &&
      adr0230.includes("xxw|xxw/s"),
  );
  const adr0231 = read("docs/adr", "0231-obs-round-takeover-fixed-frame.md");
  check(
    "OBS 固定 340×1200、普通回合不显示输出卡、首领回合自动折叠三块、底部数据贴底（ADR-0231）",
    hudSrc.includes("(!IS_OBS || bossRound)") &&
      hudSrc.includes('const OBS_BOSS_AUTOFOLD: readonly LiveCardId[] = ["bonds", "rounds", "mobs"];') &&
      hudSrc.includes("for (const k of OBS_BOSS_AUTOFOLD) next[k] = bossRoundNo > 0;") &&
      obsCss.includes("html[data-obs] #app {\n  height: 100%;\n}") &&
      /\.obs-root \{[\s\S]{0,120}?height: 100%;/.test(obsCss) &&
      /\.obs-fun \{[\s\S]{0,220}?margin-top: auto;/.test(obsCss) &&
      adr0231.includes("340×1200"),
  );
  check(
    "OBS 直播页控制通道（ADR-0228）：只认 URL 参数连本机中控台、只改六张卡折叠状态，不带参数不连接",
    liveControlSrc.includes("lcHub") &&
      liveControlSrc.includes("lcClient") &&
      liveControlSrc.includes("lcToken") &&
      liveControlSrc.includes("startLiveControl") &&
      liveControlSrc.includes("loopbackWsUrl") &&
      liveControlSrc.includes("lcGetLiveFolds") &&
      liveControlSrc.includes("lcSetLiveFold") &&
      liveControlSrc.includes('type: "ack"') &&
      !liveControlSrc.includes("fetch(") &&
      !liveControlSrc.includes("/api/") &&
      obsAppSrc.includes("startLiveControl(hudRef.value)") &&
      obsAppSrc.includes("onBeforeUnmount") &&
      hudSrc.includes("function lcSetLiveFold(") &&
      hudSrc.includes("defineExpose({ lcGetLiveFolds, lcSetLiveFold })"),
  );
  check(
    "OBS 设置页有启用 / 端口 / 地址（ADR-0226），页面文案不写操作引导",
    hudSrc.includes("OBS 浏览器源") &&
      hudSrc.includes("obsStateShort") &&
      hudSrc.includes("copyObsUrl") &&
      hudSrc.includes("OBS_PORT_DEFAULT") &&
      hudSrc.includes("IS_OBS") &&
      hudSrc.includes("P{{ p.uid }}"),
  );
}

// ── 记录视图纯内核（ADR-0107 / 0151 / 0157 / 0158）：fixture 直接对拍 ──
{
  const {
    orderBonds,
    membersByBond,
    groupEscapes,
    mergeLeakRows,
    leakCountOf,
    coverCellText,
    leakCellText,
    splitChess,
    fieldGroupsOf,
    equipSlotsOf,
    playerViewsOf,
  } = hudRecordsKernel;
  const { createChessResolver } = chessIdentityKernel;
  const resolver = createChessResolver({ charChesses: [], trapChesses: [], operators: [], players: [] });
  const look = {
    bond: (id) => ({ name: id, iconId: null }),
    bondIdent: () => null,
    band: () => null,
    bandByEffect: () => null,
    enemy: (id) => id,
    bondsOfChess: () => [],
  };

  // 漏怪：同回合同名合并（召唤标记分开）、自战 / 联防同一只取大不算双、掉血补足
  const escape = (round, enemy, patch = {}) => ({
    round,
    enemy,
    name: enemy,
    token: false,
    count: 1,
    ...patch,
  });
  const help = [escape(1, "enemy_a"), escape(1, "enemy_a"), escape(1, "enemy_t", { token: true })];
  const grouped = groupEscapes(help);
  const merged = mergeLeakRows(help, [escape(1, "enemy_a", { count: 3 })]);
  const leakCount = leakCountOf(
    new Map([
      [1, 4],
      [2, 2],
    ]),
    new Map([
      [1, 2],
      [2, 10],
    ]),
  );
  const leakRecords = {
    selfIndex: 1,
    players: [
      {
        index: 1,
        name: "P1",
        band: null,
        hp: 5,
        shopLv: 1,
        chess: [],
        bonds: [],
        rounds: [{ round: 1, chess: [], bonds: [], hpStart: 10, hpEnd: 5 }],
        escaped: [escape(1, "enemy_a"), escape(1, "enemy_a"), escape(1, "enemy_b")],
        selfLeaks: [
          {
            round: 1,
            count: 3,
            escapes: [
              { enemy: "enemy_a", token: false },
              { enemy: "enemy_a", token: false },
            ],
          },
        ],
      },
    ],
    escapes: [],
    bounties: [{ round: 1, owner: 1, enemyId: "enemy_a", count: 1 }],
    bondLayers: [],
  };
  const [leakView] = playerViewsOf(leakRecords, resolver, look, 1);
  check(
    "记录视图·漏怪：合并同名 / 自战联防取大 / 掉血补足与悬赏标记（ADR-0157 / 0158）",
    grouped.length === 2 &&
      grouped.filter((e) => e.enemy === "enemy_a")[0]?.count === 2 &&
      merged.find((e) => e.enemy === "enemy_a")?.count === 3 &&
      leakCount.shown === 14 &&
      leakCount.rounds === 2 &&
      leakCount.top === true &&
      leakView?.leaks === 5 &&
      leakView?.leakShown === 5 &&
      leakView?.leakRounds === 1 &&
      leakView?.leakTop === false &&
      leakView?.escaped.find((e) => e.enemy === "enemy_a")?.bounty === true &&
      leakView?.escaped.some((e) => e.enemy === "enemy_b" && e.bounty === undefined) &&
      leakView?.escaped.some((e) => (e.missing ?? 0) > 0),
  );

  // 下界：掉血封顶 10 且记录数没超过它 → leakTop
  const capped = leakCountOf(new Map([[3, 2]]), new Map([[3, 10]]));
  const leakBounty = playerViewsOf(
    {
      selfIndex: 1,
      players: [
        {
          index: 1,
          name: "P1",
          band: null,
          hp: 10,
          shopLv: 1,
          chess: [],
          bonds: [],
          rounds: [],
          escaped: [],
        },
      ],
      escapes: [],
    },
    resolver,
    look,
    1,
  );
  check(
    "记录视图·漏怪下界：掉血封顶回合只写 N+，没有记录时也能给空态（ADR-0157）",
    capped.top === true && capped.shown === 10 && capped.rounds === 1 && leakBounty.length === 1,
  );

  // 兜（ADR-0218）：参与兜 = 漏怪池 − 联防再漏，给所有没漏的人（含没被选进联防的那位）；
  // 实际兜 = 联防逐杀表里的击杀数；漏了的人没有这一格；老存档没有 helpBattles → 全 —
  const coverRecords = {
    selfIndex: 1,
    players: [
      {
        index: 1,
        name: "P1",
        band: null,
        hp: 10,
        shopLv: 1,
        chess: [],
        bonds: [],
        rounds: [
          { round: 4, chess: [], bonds: [] },
          { round: 9, chess: [], bonds: [] },
        ],
        escaped: [escape(9, "enemy_x")],
      },
      {
        index: 2,
        name: "P2",
        band: null,
        hp: 10,
        shopLv: 1,
        chess: [],
        bonds: [],
        rounds: [
          { round: 4, chess: [], bonds: [] },
          { round: 9, chess: [], bonds: [] },
        ],
        escaped: [escape(4, "enemy_a", { count: 7 }), escape(9, "enemy_a", { count: 3 })],
      },
      {
        index: 3,
        name: "P3",
        band: null,
        hp: 10,
        shopLv: 1,
        chess: [],
        bonds: [],
        rounds: [
          { round: 4, chess: [], bonds: [] },
          { round: 9, chess: [], bonds: [] },
        ],
        escaped: [],
      },
      {
        index: 4,
        name: "P4",
        band: null,
        hp: 10,
        shopLv: 1,
        chess: [],
        bonds: [],
        rounds: [
          { round: 4, chess: [], bonds: [] },
          { round: 9, chess: [], bonds: [] },
        ],
        escaped: [],
      },
    ],
    escapes: [],
    helpBattles: [
      { round: 4, pool: 7, escaped: 0, kills: [{ player: 4, count: 7 }] },
      { round: 9, pool: 4, escaped: 1, kills: [{ player: 3, count: 3 }] },
    ],
  };
  const coverViews = playerViewsOf(coverRecords, resolver, look, 1);
  const coverOf = (p, r) => coverViews.find((v) => v.index === p)?.rounds.find((x) => x.round === r)?.cover;
  check(
    "记录视图·兜：参与兜给所有没漏者、扣掉联防再漏；漏了的人没有（ADR-0218）",
    coverOf(1, 4)?.actual === 0 &&
      coverOf(1, 4)?.part === 7 &&
      coverOf(2, 4) === undefined &&
      coverOf(3, 4)?.actual === 0 &&
      coverOf(3, 4)?.part === 7 &&
      coverOf(4, 4)?.actual === 7 &&
      coverOf(4, 4)?.part === 7 &&
      coverOf(1, 9) === undefined &&
      coverOf(2, 9) === undefined &&
      coverOf(3, 9)?.actual === 3 &&
      coverOf(3, 9)?.part === 3 &&
      coverOf(4, 9)?.actual === 0 &&
      coverOf(4, 9)?.part === 3 &&
      leakCellText(12, 3) === "12(-3)" &&
      leakCellText(12, 0) === "12" &&
      leakCellText(0, 0) === "—" &&
      coverCellText({ actual: 0, part: 12 }) === "0(12)" &&
      coverCellText(undefined) === "—",
  );

  // 盟约：激活只看人数（chars > 0），不读客户端旧 active 布尔；排序激活在前、层数降序
  const bonds = [
    { id: "b", active: false, layer: null },
    { id: "c", active: false, layer: 5 },
    { id: "a", active: true, layer: 1 },
    { id: "d", active: true, layer: 3 },
    { id: "e", active: true, layer: null },
  ];
  const ordered = orderBonds(bonds).map((b) => b.id).join(",");
  const bondRecords = {
    selfIndex: 1,
    players: [
      {
        index: 1,
        name: "P1",
        band: null,
        hp: 10,
        shopLv: 1,
        chess: [],
        bonds: [
          { id: "b1", stack: 1, chars: 0, persist: 0, tmp: 0, total: 0, active: true },
          { id: "b2", stack: 1, chars: 1, persist: 0, tmp: 0, total: 0, active: false },
        ],
        rounds: [],
        escaped: [],
      },
    ],
    escapes: [],
    bondLayers: [],
  };
  const [bondView] = playerViewsOf(bondRecords, resolver, look, 1);
  const members = membersByBond(
    [
      { id: "chess_a", name: "甲", item: false },
      { id: "chess_b", name: "乙", item: false },
      { id: "chess_c", name: "丙", item: true },
    ],
    { ...look, bondsOfChess: (id) => (id === "chess_a" ? ["b1", "b2"] : ["b1"]) },
  );
  check(
    "记录视图·盟约：激活 = chars > 0、排序激活/层数优先、悬停成员按 bondIds 去重（ADR-0151 / 0168）",
    ordered === "d,a,e,c,b" &&
      bondView?.bonds.map((b) => b.id).join(",") === "b2,b1" &&
      bondView?.bonds.find((b) => b.id === "b1")?.active === false &&
      bondView?.bonds.find((b) => b.id === "b2")?.active === true &&
      members.get("b1")?.join(",") === "甲,乙" &&
      members.get("b2")?.join(",") === "甲",
  );

  // 掉线：只留掉线回合及之前，空布阵行整行丢
  const offlineRecords = {
    selfIndex: 1,
    players: [
      {
        index: 1,
        name: "P1",
        band: null,
        hp: 10,
        shopLv: 1,
        chess: [],
        bonds: [],
        rounds: [
          {
            round: 1,
            chess: [{ id: "chess_x", pos: 1, posKnown: true, kind: 0, inst: 1 }],
            bonds: [],
          },
          { round: 2, chess: [], bonds: [] },
          {
            round: 3,
            chess: [{ id: "chess_x", pos: 1, posKnown: true, kind: 0, inst: 2 }],
            bonds: [],
          },
        ],
        escaped: [],
        online: false,
        offlineAt: 2,
      },
    ],
    escapes: [],
  };
  const [offlineView] = playerViewsOf(offlineRecords, resolver, look, 1);
  check(
    "记录视图·掉线：离线后不再画更晚的回合，空布阵行也丢掉（ADR-0047 / 0156）",
    offlineView?.rounds.map((r) => r.round).join(",") === "1",
  );

  // 布阵：站位分出上阵 / 备战，道具跟载体，没装的落备战；装备栏按规则补格
  const view = (id, { pos = 1, posKnown = true, kind = 0, inst = 0, carrier = 0, charId = id } = {}) => ({
    id,
    name: id,
    charId,
    tier: 1,
    pos,
    posKnown,
    kind,
    item: kind !== 0,
    golden: false,
    carrier,
    carrierName: null,
    inst,
  });
  const split = splitChess([
    view("op1", { inst: 1, pos: 2 }),
    view("eq1", { inst: 11, kind: 1, carrier: 1, pos: -1 }),
    view("op2", { inst: 2, pos: -1 }),
    view("eq2", { inst: 12, kind: 1, carrier: 2, pos: -1 }),
    view("eq3", { inst: 13, kind: 1, carrier: 0, pos: -1 }),
  ]);
  const fallback = splitChess([
    view("op", { inst: 1, pos: -1, posKnown: false }),
    view("eq", { inst: 2, kind: 1, carrier: 1 }),
  ]);
  const groups = fieldGroupsOf([
    view("acrbot", { inst: 1, charId: "char_618_acrbot" }),
    view("normal", { inst: 2, charId: "char_x" }),
    ...[1, 2, 3].map((n) => view(`acr-eq-${n}`, { inst: 20 + n, kind: 1, carrier: 1 })),
    view("normal-eq", { inst: 22, kind: 1, carrier: 2 }),
    view("idle-eq", { inst: 23, kind: 1, carrier: 99 }),
  ]);
  check(
    "记录视图·布阵：站位分上阵/备战、道具跟载体、未装落备战、装备栏 6/2/兜底（ADR-0107 / 0121）",
    split.field.map((c) => c.id).join(",") === "op1,eq1" &&
      split.bench.map((c) => c.id).join(",") === "op2,eq2,eq3" &&
      fallback.field.map((c) => c.id).join(",") === "op,eq" &&
      fallback.bench.length === 0 &&
      equipSlotsOf("char_618_acrbot") === 6 &&
      equipSlotsOf("char_x") === 2 &&
      equipSlotsOf(null) === 2 &&
      groups.units[0]?.slots === 6 &&
      groups.units[0]?.items.length === 3 &&
      groups.units[1]?.slots === 2 &&
      groups.units[1]?.items.length === 1 &&
      groups.idle.map((c) => c.id).join(",") === "idle-eq",
  );
}

// ── 输出投影（ADR-0210）：行为断言直接 import 纯内核，不再拿源码正则锁 computed 写法 ──
{
  const { createOutputProjection } = hudOutput;
  const mkPlayer = (index, rounds = []) => ({
    index,
    name: `P${index}`,
    band: null,
    hp: 20,
    shopLv: 2,
    chess: [],
    bonds: [],
    rounds,
    escaped: [],
  });
  const mkRecords = (patch = {}) => ({ selfIndex: 1, players: [], escapes: [], ...patch });
  const mkRound = (round, chess = [], extra = {}) => ({ round, chess, bonds: [], ...extra });
  const mkChess = (id, { pos = 1, kind = 0, inst = 0, posKnown = true } = {}) => ({
    id,
    pos,
    kind,
    inst,
    posKnown,
  });
  const mkResolver = ({ byId = {}, byIdent = {}, names = {} } = {}) => ({
    chessById: (id, owner) => {
      const hit = byId[`${owner}:${id}`] ?? byId[id];
      return hit
        ? {
            charId: hit.charId ?? null,
            name: hit.name ?? id,
            tier: hit.tier ?? 0,
            item: hit.item === true,
            golden: hit.golden === true,
          }
        : { charId: null, name: id, tier: 0, item: false, golden: false };
    },
    chessByIdent: (ident, owner) => {
      const hit = byIdent[`${owner}:${ident}`] ?? byIdent[ident];
      return hit
        ? {
            charId: hit.charId ?? null,
            name: hit.name ?? `#${ident}`,
            golden: hit.golden === true,
            tier: hit.tier ?? 0,
          }
        : { charId: null, name: `#${ident}`, golden: false, tier: 0 };
    },
    charName: (id) => names[id] ?? null,
  });
  const mkStatus = (patch = {}) => ({
    state: 4,
    round: 14,
    forceEnd: 0,
    players: [],
    escaped: 0,
    selfTotal: 0,
    selfKilled: 0,
    selfEscaped: 0,
    addr: "",
    ...patch,
  });
  const resolver = mkResolver({
    byId: {
      chess_a: { charId: "char_a", name: "甲" },
      chess_b: { charId: "char_b", name: "乙" },
      chess_c: { charId: "char_c", name: "丙" },
    },
    byIdent: {
      100: { charId: "char_a", name: "甲", tier: 2 },
      200: { charId: "char_b", name: "乙", tier: 1 },
      300: { charId: "char_c", name: "丙" },
      400: { charId: "char_d", name: "丁" },
      500: { charId: "char_e", name: "戊" },
    },
    names: { char_a: "甲", char_b: "乙", char_c: "丙", char_d: "丁", char_e: "戊" },
  });

  // 记录侧：总输出模式
  {
    const records = mkRecords({
      players: [
        mkPlayer(1, [
          mkRound(14, [mkChess("chess_a", { inst: 1 }), mkChess("chess_a", { inst: 2 })], {
            gameSecs: 10,
            battleSecs: 20,
          }),
        ]),
        mkPlayer(2, [
          mkRound(14, [mkChess("chess_b", { inst: 2 })], { gameSecs: 10, battleSecs: 20 }),
        ]),
      ],
      charOutput: [
        {
          round: 14,
          charId: "char_a",
          damage: 100,
          maxHit: 60,
          byType: [0, 80, 20, 0, 500, 7],
          summon: 10,
        },
        { round: 14, charId: "char_b", damage: 50 },
        { round: 13, charId: "char_a", damage: 999 },
      ],
    });
    const out = createOutputProjection().record({
      records,
      self: 1,
      recordOutputTotal: true,
      resolver,
    });
    const row = out.byRound.get(14);
    const tip = row?.chars[0]?.tip ?? "";
    check(
      "输出投影·记录页：只留自己布阵里的干员，分母按留下的重算，悬停带分桶 / 单次最高 / 召唤物（ADR-0145 / 0146 / 0203）",
      out.bossMode === false &&
        out.byRound.size === 1 &&
        !!row &&
        row.total === 100 &&
        row.chars.length === 1 &&
        row.chars[0].charId === "char_a" &&
        row.chars[0].damage === 100 &&
        row.chars[0].pct === 100 &&
        row.chars[0].copies === 2 &&
        row.chars[0].dps === 10 &&
        row.secs === 10 &&
        row.chars[0].maxHit === 60 &&
        row.chars[0].secs === 10 &&
        row.chars[0].dmgTotal === 107 &&
        row.chars[0].dmgSlices
          .map((s) => `${s.type}:${s.name}:${s.value}:${s.pct.toFixed(1)}`)
          .join(",") === "1:物理:80:74.8,2:法术:20:18.7,5:元素:7:6.5" &&
        row.chars[0].notes.includes("场上 2 只，这一行是 2 只合计（客户端按干员合并）") &&
        row.chars[0].notes.includes("含召唤物/装置 10") &&
        /占我方 100\.0%/.test(tip) &&
        /场上 2 只，这一行是 2 只合计（客户端按干员合并）/.test(tip) &&
        /DPS 10（游戏时间 10秒）/.test(tip) &&
        /伤害构成 物理 80 · 法术 20 · 元素 7/.test(tip) &&
        !/治疗/.test(tip) &&
        /单次最高 60/.test(tip) &&
        /含召唤物\/装置 10/.test(tip),
    );
  }

  // 记录侧：默认对领袖 / 回退总输出 / 老存档
  {
    const records = mkRecords({
      players: [
        mkPlayer(1, [
          mkRound(14, [mkChess("chess_a", { inst: 101 }), mkChess("chess_b", { inst: 102 })]),
        ]),
        mkPlayer(2, [mkRound(14, [mkChess("chess_c", { inst: 201 })])]),
      ],
      bossHits: [
        { round: 14, player: 1, inst: 101, damage: 300, hits: 3, maxHit: 120 },
        { round: 14, player: 1, inst: 102, damage: 200, hits: 2, maxHit: 90 },
        { round: 14, player: 2, inst: 201, damage: 999, hits: 1, maxHit: 999 },
      ],
      charOutput: [
        {
          round: 14,
          charId: "char_a",
          damage: 800,
          maxHit: 99,
          byType: [0, 80, 20, 0, 0, 7],
        },
      ],
    });
    const out = createOutputProjection().record({
      records,
      self: 1,
      recordOutputTotal: false,
      resolver,
    });
    const row = out.byRound.get(14);
    check(
      "输出投影·记录页：有 bossHits 时默认对领袖，同名多实例一只一行、只算自己；悬停带总输出伤害构成（ADR-0204 §17 / §20 / ADR-0219）",
      out.bossMode === true &&
        !!row &&
        row.total === 500 &&
        row.chars.length === 2 &&
        row.chars.map((c) => c.key).join(",") === "i101,i102" &&
        row.chars.map((c) => c.inst).join(",") === "101,102" &&
        row.chars.map((c) => c.charId).join(",") === "char_a,char_b" &&
        row.chars.every((c) => c.copies === 1 && c.damage > 0) &&
        /对领袖 300/.test(row.chars[0].tip) &&
        /占我方 60\.0%/.test(row.chars[0].tip) &&
        /单次最高 120/.test(row.chars[0].tip) &&
        // 对领袖行没有逐类型数据：引用客户端总输出分桶，并明确标源（ADR-0219）
        /伤害构成（客户端总输出）物理 80 · 法术 20 · 元素 7/.test(row.chars[0].tip) &&
        row.chars[0].maxHit === 120 &&
        row.chars[0].dmgTotal === 107 &&
        row.chars[0].dmgSlices.map((s) => s.type).join(",") === "1,2,5" &&
        row.chars[1].dmgSlices.length === 0 &&
        !row.chars.some((c) => c.charId === "char_c"),
    );

    const fallback = createOutputProjection().record({
      records: mkRecords({
        players: records.players,
        bossHits: records.bossHits,
        charOutput: [{ round: 14, charId: "char_a", damage: 77 }],
      }),
      self: 1,
      recordOutputTotal: true,
      resolver,
    });
    const oldSave = createOutputProjection().record({
      records: mkRecords({
        players: [mkPlayer(1, [mkRound(15, [mkChess("chess_a", { inst: 1 })])])],
        damagePairs: [{ round: 15, source: "char_a", target: "enemy_x", damage: 88 }],
      }),
      self: 1,
      recordOutputTotal: false,
      resolver,
    });
    check(
      "输出投影·记录页：recordOutputTotal 或无 bossHits 时回退总输出；老存档走 damagePairs、只留 14/15 回合（ADR-0204 §17 / ADR-0116）",
      fallback.bossMode === false &&
        fallback.byRound.get(14)?.chars[0]?.charId === "char_a" &&
        fallback.byRound.get(14)?.total === 77 &&
        oldSave.bossMode === false &&
        oldSave.byRound.get(15)?.chars[0]?.charId === "char_a" &&
        oldSave.byRound.get(15)?.chars[0]?.damage === 88 &&
        !oldSave.byRound.has(14),
    );
  }

  // 记录侧：首领段视图
  {
    const records = mkRecords({
      players: [
        mkPlayer(1, [
          mkRound(14, [mkChess("chess_a", { inst: 11 }), mkChess("chess_b", { inst: 12 })], {
            gameSecs: 20,
            battleSecs: 40,
          }),
        ]),
        mkPlayer(2, [mkRound(14, [mkChess("chess_c", { inst: 21 })], { gameSecs: 20 })]),
      ],
      bossHp: [{ round: 14, hp: 1000 }],
      bossPlayers: [
        { round: 14, owner: 1, ratio: 0.5, damage: 500 },
        { round: 14, owner: 2, ratio: 0.5, damage: 500 },
      ],
      bossDamage: [
        { round: 14, owner: 1, chess: 100, damage: 300 },
        { round: 14, owner: 1, chess: 200, damage: 200 },
        { round: 14, owner: 2, chess: 300, damage: 50 },
        { round: 14, owner: 2, chess: 400, damage: 40 },
      ],
      bossHits: [
        { round: 14, player: 1, inst: 11, damage: 300, hits: 1, maxHit: 300 },
        { round: 14, player: 1, inst: 12, damage: 200, hits: 1, maxHit: 200 },
        { round: 14, player: 2, inst: 21, damage: 50, hits: 1, maxHit: 50 },
      ],
    });
    const views = createOutputProjection().record({
      records,
      self: 1,
      recordOutputTotal: false,
      resolver,
    }).bossRoundViews;
    const view = views[0];
    check(
      "输出投影·首领段：榜单前三按伤害取、实例号对上上行、占比按领袖总生命、DPS 用游戏钟；不再带悬停（ADR-0160 / ADR-0204 / ADR-0221）",
      views.length === 1 &&
        view.round === 14 &&
        view.hp === 1000 &&
        view.battleSecs === 20 &&
        view.items.length === 3 &&
        view.items[0].key === "14-1-i11" &&
        view.items[0].inst === 11 &&
        view.items[0].damage === 300 &&
        view.items[0].pct === 30 &&
        view.items[0].dps === 15 &&
        view.items[1].key === "14-1-i12" &&
        view.items[1].dps === 10 &&
        view.items[1].pct === 20 &&
        view.items[2].key === "14-2-i21" &&
        view.items[2].damage === 50 &&
        view.players.length === 2 &&
        view.players[0].self === true &&
        view.players[1].self === false,
    );
  }

  // 记录侧：同名同 chessId 的两个实例（ADR-0204 §20）
  {
    const two = mkResolver({
      byId: {
        chess_a: { charId: "char_x", name: "同名" },
        chess_a2: { charId: "char_x", name: "同名" },
      },
      byIdent: { 100: { charId: "char_x", name: "同名" } },
      names: { char_x: "同名" },
    });
    const records = mkRecords({
      players: [
        mkPlayer(1, [
          mkRound(14, [mkChess("chess_a", { inst: 11 }), mkChess("chess_a2", { inst: 12 })]),
        ]),
      ],
      bossHp: [{ round: 14, hp: 1000 }],
      bossDamage: [
        { round: 14, owner: 1, chess: 100, damage: 300 },
        { round: 14, owner: 1, chess: 100, damage: 300 },
      ],
      bossHits: [
        { round: 14, player: 1, inst: 11, damage: 300, hits: 1, maxHit: 300 },
        { round: 14, player: 1, inst: 12, damage: 300, hits: 1, maxHit: 300 },
      ],
    });
    const items =
      createOutputProjection().record({
        records,
        self: 1,
        recordOutputTotal: false,
        resolver: two,
      }).bossRoundViews[0]?.items ?? [];
    check(
      "输出投影·首领段：同名同 chessId 的两个实例靠上行实例号各占一行（ADR-0204 §20）",
      items.length === 2 &&
        items.map((i) => i.key).join(",") === "14-1-i11,14-1-i12" &&
        items.every((i) => i.charId === "char_x" && i.inst > 0),
    );
  }

  // 实况侧：非首领输出卡 + guard
  {
    const records = mkRecords({
      players: [
        mkPlayer(1, [mkRound(14, [mkChess("chess_a", { inst: 1 })])]),
        mkPlayer(2, [mkRound(14, [mkChess("chess_b", { inst: 2 })])]),
      ],
    });
    const status = mkStatus({
      state: 4,
      round: 14,
      charOutputRound: 14,
      gameSecs: 10,
      battleSecs: 20,
      charOutput: [
        {
          charId: "char_a",
          damage: 100,
          maxHit: 60,
          byType: [0, 80, 20, 0, 500, 7],
          summon: 10,
        },
        { charId: "char_b", damage: 50 },
      ],
    });
    const p = createOutputProjection();
    const out = p.live({ status, records, self: 1, resolver });
    const rows = out.liveOutputRows;
    check(
      "输出投影·实况：只留自己的干员（不再画联防行）、×N、DPS 用游戏钟、总计与回合号从快照派生；悬停带图表数据（ADR-0123 / 0136 / 0160 / 0216 / 0221）",
      out.bossRound === false &&
        out.bossHitMine === 0 &&
        out.liveBattleSecs === 10 &&
        out.liveOutputRound === 14 &&
        out.field?.get("char_a") === 1 &&
        rows.length === 1 &&
        rows[0].charId === "char_a" &&
        rows[0].rank === 1 &&
        rows[0].damage === 100 &&
        rows[0].dps === 10 &&
        rows[0].copies === 1 &&
        rows[0].maxHit === 60 &&
        rows[0].secs === 10 &&
        rows[0].dmgTotal === 107 &&
        rows[0].dmgSlices
          .map((s) => `${s.type}:${s.value}:${s.pct.toFixed(1)}`)
          .join(",") === "1:80:74.8,2:20:18.7,5:7:6.5" &&
        rows[0].notes.includes("含召唤物/装置 10") &&
        out.otherRows === 1 &&
        out.liveOutputTotal === 100 &&
        out.liveOutputTotalDps === 10 &&
        /占本场 100\.0%/.test(rows[0].tip) &&
        /伤害构成 物理 80 · 法术 20 · 元素 7/.test(rows[0].tip) &&
        /单次最高 60/.test(rows[0].tip) &&
        /含召唤物\/装置 10/.test(rows[0].tip) &&
        !/联防/.test(rows[0].tip) &&
        !rows.some((r) => r.charId === "char_b") &&
        out.diagnostics.length === 0,
    );

    const statusAdded = mkStatus({
      state: 4,
      round: 14,
      charOutputRound: 14,
      gameSecs: 10,
      battleSecs: 20,
      charOutput: [
        { charId: "char_a", damage: 100 },
        { charId: "char_b", damage: 50 },
        { charId: "char_x", damage: 10 },
      ],
    });
    const out2 = p.live({ status: statusAdded, records, self: 1, resolver });
    const out3 = p.live({ status: statusAdded, records, self: 1, resolver });
    check(
      "输出投影·实况：基线只放行能验证归属的行，且只画自己的干员、丢掉的行只写一次诊断（ADR-0128 / 0204 §18 / 0216）",
      out2.liveOutputRows.length === 1 &&
        out2.liveOutputRows[0].charId === "char_a" &&
        !out2.liveOutputRows.some((r) => r.charId === "char_x" || r.charId === "char_b") &&
        out2.otherRows === 1 &&
        out2.diagnostics.length === 1 &&
        /^\[output-guard\] R14 丢掉 1 行中途冒出来、不在我场上的：char_x$/.test(out2.diagnostics[0]) &&
        out3.diagnostics.length === 0,
    );

    // 布阵晚到 → 先宽着收，布阵一到就收紧基线
    const pLate = createOutputProjection();
    const noFieldStatus = mkStatus({
      state: 4,
      round: 14,
      charOutputRound: 14,
      gameSecs: 10,
      charOutput: [
        { charId: "char_a", damage: 100 },
        { charId: "char_y", damage: 20 },
      ],
    });
    const unknownRounds = mkRecords({
      players: [
        mkPlayer(1, [mkRound(14, [mkChess("chess_a", { inst: 1, posKnown: false })])]),
      ],
    });
    const before = pLate.live({
      status: noFieldStatus,
      records: unknownRounds,
      self: 1,
      resolver,
    });
    const knownRounds = mkRecords({
      players: [mkPlayer(1, [mkRound(14, [mkChess("chess_a", { inst: 1 })])])],
    });
    const after = pLate.live({ status: noFieldStatus, records: knownRounds, self: 1, resolver });
    check(
      "输出投影·实况：布阵读到后立即收紧基线，认不出归属的键不再放行（ADR-0128 / 0204 §18）",
      before.liveOutputRows.length === 2 &&
        before.field === null &&
        after.liveOutputRows.length === 1 &&
        after.liveOutputRows[0].charId === "char_a" &&
        after.diagnostics.length === 2 &&
        /^\[output-guard\] R14 收紧基线：1 行认不出归属的不再放行$/.test(after.diagnostics[0]) &&
        /^\[output-guard\] R14 丢掉 1 行中途冒出来、不在我场上的：char_y$/.test(after.diagnostics[1]),
    );

    // 整张表都不是我的 → 按住上一份（peak 也不跟着换）
    const pAll = createOutputProjection();
    const first = pAll.live({
      status: mkStatus({
        state: 4,
        round: 14,
        charOutputRound: 14,
        gameSecs: 10,
        charOutput: [{ charId: "char_a", damage: 100, maxHit: 60 }],
      }),
      records,
      self: 1,
      resolver,
    });
    const foreign = pAll.live({
      status: mkStatus({
        state: 4,
        round: 14,
        charOutputRound: 14,
        gameSecs: 10,
        charOutput: [{ charId: "char_x", damage: 10, maxHit: 99 }],
      }),
      records,
      self: 1,
      resolver,
    });
    check(
      "输出投影·实况：整张表都不是我的时按住上一份行，单次最高不跟着混进来（ADR-0146 / ADR-0204 §18）",
      first.liveOutputRows.length === 1 &&
        foreign.liveOutputRows.length === 1 &&
        foreign.liveOutputRows[0].charId === "char_a" &&
        foreign.liveOutputRows[0].damage === 100 &&
        !/单次最高/.test(foreign.liveOutputRows[0].tip) &&
        foreign.diagnostics.length === 1 &&
        /^\[output-guard\] R14 整张表 1 行都不是我的 → 按住上一份$/.test(foreign.diagnostics[0]),
    );

    // 召唤物 / 装置不受基线约束
    const pTok = createOutputProjection();
    const tok = pTok.live({
      status: mkStatus({
        state: 4,
        round: 14,
        charOutputRound: 14,
        gameSecs: 10,
        charOutput: [
          { charId: "char_a", damage: 100 },
          { charId: "token_1_x", damage: 30 },
          { charId: "trap_2", damage: 5 },
        ],
      }),
      records,
      self: 1,
      resolver,
    });
    check(
      "输出投影·实况：召唤物 / 装置行不受回合基线约束，名字与原始键写进行（ADR-0203）",
      tok.liveOutputRows.length === 3 &&
        tok.liveOutputRows.some(
          (r) => r.charId === "token_1_x" && r.name === "召唤物" && /原始键 token_1_x/.test(r.tip),
        ) &&
        tok.liveOutputRows.some((r) => r.charId === "trap_2" && r.name === "道具") &&
        tok.diagnostics.length === 0,
    );

    // 每个投影器一份基线（两个窗口各一份）
    const pa = createOutputProjection();
    const pb = createOutputProjection();
    const statusMixed = mkStatus({
      state: 4,
      round: 14,
      charOutputRound: 14,
      gameSecs: 10,
      charOutput: [
        { charId: "char_a", damage: 100 },
        { charId: "char_x", damage: 10 },
      ],
    });
    const a = pa.live({ status: statusMixed, records, self: 1, resolver });
    const b = pb.live({ status: statusMixed, records, self: 1, resolver });
    check(
      "输出投影·实况：基线状态在投影器实例里，两个实例互不影响（每个窗口一份）",
      a.diagnostics.length === 1 &&
        b.diagnostics.length === 1 &&
        /建基线/.test(a.diagnostics[0]) &&
        /建基线/.test(b.diagnostics[0]),
    );
  }

  // 实况侧：首领回合
  {
    const records = mkRecords({
      players: [
        mkPlayer(1, [
          mkRound(14, [mkChess("chess_a", { inst: 101 }), mkChess("chess_b", { inst: 102 })]),
        ]),
        mkPlayer(2, [mkRound(14, [mkChess("chess_c", { inst: 201 })])]),
      ],
    });
    const status = mkStatus({
      state: 4,
      round: 14,
      charOutputRound: 14,
      gameSecs: 10,
      bossHp: 1000,
      bossTotal: 500,
      bossDamage: [
        { uid: 1, chess: 100, damage: 300 },
        { uid: 1, chess: 200, damage: 200 },
        { uid: 1, chess: 400, damage: 100 },
        { uid: 1, chess: 500, damage: 50 },
      ],
      bossHits: [
        { player: 1, inst: 101, damage: 300, hits: 3, maxHit: 120, bySrc: [0, 300, 0, 0] },
        { player: 1, inst: 102, damage: 200, hits: 2, maxHit: 90, bySrc: [0, 200, 0, 0] },
        { player: 2, inst: 201, damage: 999, hits: 1, maxHit: 999, bySrc: [0, 999, 0, 0] },
      ],
      charOutput: [
        {
          charId: "char_a",
          damage: 250,
          maxHit: 99,
          byType: [0, 80, 20, 0, 0, 7],
          summon: 10,
        },
      ],
    });
    const out = createOutputProjection().live({ status, records, self: 1, resolver });
    const rows = out.liveOutputRows;
    check(
      "输出投影·实况：首领回合用上行行、按实例各一行，榜单前三去重排序、DPS 用游戏钟；悬停图表沿用命中 / 客户端表说明（ADR-0204 §12 / §15 / §20 / 0221）",
      out.bossRound === true &&
        out.bossHitMine === 500 &&
        out.bossDmgRows.length === 3 &&
        out.bossDmgRows.map((r) => r.key).join(",") === "1-i101,1-i102,1-400-100" &&
        out.bossDmgRows[0].inst === 101 &&
        out.bossDmgRows[0].dps === 30 &&
        out.bossDmgRows[0].pct === 30 &&
        out.bossDmgRows.every((r) => r.self === true && r.ofHp === true) &&
        rows.length === 2 &&
        rows.map((r) => r.key).join(",") === "1-101,1-102" &&
        rows[0].charId === "char_a" &&
        rows[0].damage === 300 &&
        rows[0].pct === 60 &&
        rows[0].dps === 30 &&
        rows[1].damage === 200 &&
        rows[1].pct === 40 &&
        rows[1].dps === 20 &&
        rows[0].maxHit === 120 &&
        rows[0].secs === 10 &&
        rows[0].dmgTotal === 107 &&
        rows[0].dmgSlices
          .map((s) => `${s.type}:${s.value}:${s.pct.toFixed(1)}`)
          .join(",") === "1:80:74.8,2:20:18.7,5:7:6.5" &&
        rows[0].notes.includes("命中 3 次") &&
        rows[0].notes.includes("客户端表 250（打所有敌人，偏低）") &&
        rows[1].dmgSlices.length === 0 &&
        /对领袖（上行）300 · 占我方对领袖 60\.0%/.test(rows[0].tip) &&
        /命中 3 次 · 单次最高 120/.test(rows[0].tip) &&
        /客户端表 250（打所有敌人，偏低）/.test(rows[0].tip) &&
        out.liveOutputTotal === 500 &&
        out.liveOutputTotalDps === 50 &&
        out.diagnostics.length === 0,
    );

    // 同名同 chessId 的两个实例（R14/R15）：榜单前三靠上行实例号拆行；
    // 同一个 key 的重复行在没实例可认时去重。
    const same = mkResolver({
      byId: {
        chess_a: { charId: "char_x", name: "同名" },
        chess_a2: { charId: "char_x", name: "同名" },
      },
      byIdent: {
        100: { charId: "char_x", name: "同名" },
        400: { charId: "char_d", name: "丁" },
      },
      names: { char_x: "同名", char_d: "丁" },
    });
    const dupStatus = mkStatus({
      state: 4,
      round: 14,
      charOutputRound: 14,
      gameSecs: 10,
      bossHp: 1000,
      bossDamage: [
        { uid: 1, chess: 100, damage: 300 },
        { uid: 1, chess: 100, damage: 300 },
        { uid: 1, chess: 400, damage: 100 },
        { uid: 1, chess: 400, damage: 100 },
      ],
      bossHits: [
        { player: 1, inst: 11, damage: 300, hits: 1, maxHit: 300, bySrc: [0, 300, 0, 0] },
        { player: 1, inst: 12, damage: 300, hits: 1, maxHit: 300, bySrc: [0, 300, 0, 0] },
      ],
    });
    const dupRec = mkRecords({
      players: [
        mkPlayer(1, [
          mkRound(14, [mkChess("chess_a", { inst: 11 }), mkChess("chess_a2", { inst: 12 })]),
        ]),
      ],
    });
    const dups = createOutputProjection().live({
      status: dupStatus,
      records: dupRec,
      self: 1,
      resolver: same,
    });
    check(
      "输出投影·实况：同名实例按上行实例号各一行、重复 key 去重、榜单只留前三（ADR-0204 §15 / §20）",
      dups.bossDmgRows.length === 3 &&
        dups.bossDmgRows.map((r) => r.key).join(",") === "1-i11,1-i12,1-400-100" &&
        dups.bossDmgRows.filter((r) => r.charId === "char_x").length === 2 &&
        dups.bossDmgRows.map((r) => r.damage).join(",") === "300,300,100",
    );

    // 未解析的实例也留着：#inst 兜底（ADR-0204 §13）
    const orphan = createOutputProjection().live({
      status: mkStatus({
        state: 4,
        round: 14,
        charOutputRound: 14,
        gameSecs: 10,
        bossHits: [
          { player: 1, inst: 999, damage: 50, hits: 1, maxHit: 50, bySrc: [0, 50, 0, 0] },
        ],
      }),
      records: mkRecords({
        players: [mkPlayer(1, [mkRound(14, [mkChess("chess_a", { inst: 1 })])])],
      }),
      self: 1,
      resolver,
    });
    check(
      "输出投影·实况：认不出干员的棋子实例仍以 #inst 留行（ADR-0204 §13）",
      orphan.bossRound === true &&
        orphan.bossHitMine === 50 &&
        orphan.liveOutputRows.length === 1 &&
        orphan.liveOutputRows[0].key === "1-999" &&
        orphan.liveOutputRows[0].charId === "#999" &&
        orphan.liveOutputRows[0].name === "#999" &&
        /对领袖（上行）50/.test(orphan.liveOutputRows[0].tip),
    );

    // 备战 / 结算：本拍 bossHits 已清空（或已经是下一场的），上一场是首领时记录里还有那一回合的上行。
    // 不能因此降级成上一场的总表 —— 那会把队友行和「合计」一起带出来（ADR-0216）。
    const carryRecords = mkRecords({
      players: [
        mkPlayer(1, [mkRound(14, [mkChess("chess_a", { inst: 101 })])]),
        mkPlayer(2, [mkRound(14, [mkChess("chess_c", { inst: 201 })])]),
      ],
      bossHits: [
        { round: 14, player: 1, inst: 101, damage: 300, hits: 3, maxHit: 120 },
        { round: 14, player: 2, inst: 201, damage: 999, hits: 1, maxHit: 999 },
      ],
    });
    const carryStatus = mkStatus({
      state: 3,
      round: 15,
      charOutputRound: 14,
      gameSecs: 10,
      charOutput: [
        { charId: "char_a", damage: 250 },
        { charId: "char_c", damage: 50 },
      ],
      bossHits: [],
    });
    const carry = createOutputProjection().live({
      status: carryStatus,
      records: carryRecords,
      self: 1,
      resolver,
    });
    check(
      "输出投影·实况：上一场是首领时，备战/结算仍守住那一场的上行行，不降级成总表（ADR-0204 / 0216）",
      carry.bossRound === true &&
        carry.bossHitMine === 300 &&
        carry.liveOutputRound === 14 &&
        carry.liveOutputRows.length === 1 &&
        carry.liveOutputRows[0].key === "1-101" &&
        carry.liveOutputRows[0].damage === 300 &&
        /对领袖（上行）300/.test(carry.liveOutputRows[0].tip) &&
        !carry.liveOutputRows.some((r) => r.charId === "char_c"),
    );

    // 战斗结束后的备战 / 结算拍：LiveStatus 只在战斗阶段带游戏钟（其余阶段是 0），
    // 但输出卡还留着上一场的行。分母必须沿用该回合记录里已落盘的 gameSecs，不能整个「—」。
    {
      const doneRec = mkRecords({
        players: [
          mkPlayer(1, [
            mkRound(14, [mkChess("chess_a", { inst: 1 })], { gameSecs: 20, battleSecs: 40 }),
          ]),
        ],
      });
      const done = createOutputProjection().live({
        status: mkStatus({
          state: 3,
          round: 15,
          charOutputRound: 14,
          gameSecs: 0,
          battleSecs: 0,
          charOutput: [{ charId: "char_a", damage: 1000 }],
        }),
        records: doneRec,
        self: 1,
        resolver,
      });
      check(
        "输出投影·实况：战斗结束后 DPS 沿用该回合记录的游戏钟，不显示「—」（ADR-0244）",
        done.liveBattleSecs === 20 &&
          done.liveOutputTotalDps === 50 &&
          done.liveOutputRows.length === 1 &&
          done.liveOutputRows[0].secs === 20 &&
          done.liveOutputRows[0].dps === 50 &&
          /DPS 50（游戏时间 20秒）/.test(done.liveOutputRows[0].tip),
      );
    }

    // 结算拍：R15 的上行从本拍 status 清掉了，但 records 还留着最后一回合那份；
    // 最后一回合是首领时仍应画「对领袖」，而不是退回总表。
    const finalRecords = mkRecords({
      players: [
        mkPlayer(1, [mkRound(15, [mkChess("chess_a", { inst: 101 })])]),
        mkPlayer(2, [mkRound(15, [mkChess("chess_c", { inst: 201 })])]),
      ],
      bossHits: [
        { round: 15, player: 1, inst: 101, damage: 400, hits: 4, maxHit: 150 },
        { round: 15, player: 2, inst: 201, damage: 999, hits: 1, maxHit: 999 },
      ],
    });
    const finalOut = createOutputProjection().live({
      status: mkStatus({
        state: 7,
        round: 15,
        charOutputRound: 15,
        charOutput: [
          { charId: "char_a", damage: 250 },
          { charId: "char_c", damage: 50 },
        ],
        bossHits: [],
      }),
      records: finalRecords,
      self: 1,
      resolver,
    });
    check(
      "输出投影·实况：结算拍仍守住最后一回合的上行行，不被清空的 bossHits 降级（ADR-0204 / 0216）",
      finalOut.bossRound === true &&
        finalOut.bossHitMine === 400 &&
        finalOut.liveOutputRows.length === 1 &&
        finalOut.liveOutputRows[0].charId === "char_a" &&
        finalOut.liveOutputRows[0].damage === 400 &&
        /对领袖（上行）400/.test(finalOut.liveOutputRows[0].tip),
    );
  }
}

// ── 快照视图 / 状态纯内核（ADR-0043 / 0044 / 0060 / 0130 / 0169 / 0101）：fixture 直接对拍 ──
{
  const {
    phaseLabelOf,
    phaseLabelOfLive,
    phaseDetailOf,
    phaseKindOf,
    countdownOf,
    fmtCountdown,
    statusViewOf,
    liveStatusOf,
    liveRoundOf,
    roundTypeOf,
    pickedTypesOf,
    autoMarksOf,
    battleSignatureOf,
    compositionOfEntries,
  } = liveRoundsKernel;
  const { statusHeadOf, cardKindsOf, roundCardsOf, enemyStatAnomalyOf } = hudStatusKernel;

  const nowMs = 1_000_000_000;
  const status = {
    state: 3,
    round: 3,
    forceEnd: 1_000_042,
    players: [
      { uid: 1, hp: 20, shopLv: 2, finish: false, connect: true },
      { uid: 2, hp: 18, shopLv: 1, finish: false, connect: false },
    ],
    escaped: 2,
    selfTotal: 3,
    selfKilled: 2,
    selfEscaped: 1,
    kills: 5,
    enemyEscaped: 4,
    enemyEncountered: 6,
    addr: "0x1",
  };
  const live = {
    phase: "live",
    running: true,
    elevated: true,
    pid: 1,
    classAddr: null,
    scannedMs: 12,
    rounds: {},
    scene: null,
    status,
  };
  const view = statusViewOf(live, nowMs);
  check(
    "快照状态：阶段文案不并档、倒计时按 forceEnd、状态行拼出生命/自战/击杀/漏怪（ADR-0043 / 0160）",
    phaseLabelOf(0) === "准备阶段" &&
      phaseLabelOf(1) === "准备阶段" &&
      phaseLabelOf(2) === "特训备战" &&
      phaseLabelOf(3) === "备战" &&
      phaseLabelOf(7) === "结算" &&
      phaseLabelOf(999) === "阶段999" &&
      phaseLabelOf(null) === "—" &&
      phaseDetailOf(0) === "未开始" &&
      phaseKindOf(4) === "battle" &&
      phaseKindOf(2) === "prepare" &&
      phaseKindOf(7) === "other" &&
      phaseLabelOfLive({ status: { state: 3 } }) === "备战" &&
      phaseLabelOfLive({ status: null, scene: {} }) === "准备阶段" &&
      phaseLabelOfLive(null) === "—" &&
      countdownOf(status, nowMs) === 42 &&
      fmtCountdown(42) === "0:42" &&
      fmtCountdown(3601) === "1:00:01" &&
      fmtCountdown(-1) === "—" &&
      liveRoundOf(live) === 3 &&
      liveRoundOf({ status: { round: 16 } }) === null &&
      view?.head === "第 3 回合 · 备战 · 剩余 0:42" &&
      view?.players === "20 / 18" &&
      view?.self === "自战 2/3 · 漏 1" &&
      view?.leaks === "漏 2 只" &&
      view?.kind === "prepare" &&
      view?.text.includes("生命 20 / 18") &&
      view?.text.includes("击杀 5") &&
      view?.hint.includes("玩家 2：生命 18、商店 1、掉线"),
  );

  const head = statusHeadOf(live, "终极", nowMs);
  const headSceneOnly = statusHeadOf({ ...live, status: null, scene: {} }, "终极", nowMs);
  const headEmpty = statusHeadOf(null, "终极", 0);
  check(
    "快照状态头：回合 / 阶段 / 倒计时缺数据用「—」，只有 scene 时按准备阶段（ADR-0044）",
    head.mode === "终极" &&
      head.round === "第 3 回合" &&
      head.phase === "备战" &&
      head.countdown === "0:42" &&
      head.kind === "prepare" &&
      headSceneOnly.round === "—" &&
      headSceneOnly.phase === "准备阶段" &&
      headSceneOnly.countdown === "—" &&
      headSceneOnly.kind === "prepare" &&
      headEmpty.round === "—" &&
      headEmpty.phase === "—" &&
      headEmpty.kind === "other",
  );

  const chips = [
    [liveStatusOf(null, true), "等待进局", "idle"],
    [liveStatusOf({ phase: "build", running: false, elevated: true }, true), "版本不符", "warn"],
    [liveStatusOf({ phase: "error", running: false, elevated: true }, true), "读不了", "error"],
    [liveStatusOf({ phase: "scanning", running: true, elevated: true }, true), "扫描中", "busy"],
    [liveStatusOf({ phase: "live", running: true, elevated: true, rounds: { "1": [] } }, true), "已就绪", "live"],
    [liveStatusOf({ phase: "live", running: true, elevated: true, rounds: {}, scene: {} }, true), "已连上", "live"],
    [liveStatusOf({ phase: "done", running: false, elevated: true }, true), "等待进局", "idle"],
    [liveStatusOf({ phase: "idle", running: false, elevated: false }, false), "未提权", "warn"],
  ];
  check(
    "快照状态标：无 live / 版本闸 / 读不了 / 扫描中 / 已就绪 / 已连上 / 已结算 / 未提权（ADR-0060 / 0183）",
    chips.every(([status, text, cls]) => status.text === text && status.cls === cls),
  );

  const enemyFile = {
    specialEnemyRandomTypeDict: {
      SPECIAL: { count: -1 },
      FLY: { count: 3 },
      TIMES: { count: 3 },
      ELEMENT: { count: 3 },
    },
  };
  const pickedRounds = Object.fromEntries(
    Array.from({ length: 15 }, (_, i) => [
      String(i + 1),
      [{ key: `enemy_${i + 1}`, count: 1, action: 0, type: 2 + (i % 3) }],
    ]),
  );
  const typedLive = { rounds: pickedRounds };
  const marks = autoMarksOf(enemyFile, typedLive);
  const signature = battleSignatureOf(enemyFile, typedLive);
  const shortRounds = { rounds: { 1: [{ key: "enemy_1", count: 1, action: 0, type: 2 }] } };
  const composite = compositionOfEntries([
    { key: "enemy_a", count: 2, action: 0, type: 2 },
    { key: "enemy_a", count: 1, action: 1, type: 2 },
    { key: "enemy_zero", count: 0, action: 0, type: 2 },
    { key: "enemy_b", count: 1, action: 0, type: 3 },
  ]);
  check(
    "快照排期：SPECIAL 不投票、正好 3 类才认抽中、15 回合齐全才出指纹（ADR-0042 / 0038）",
    roundTypeOf(enemyFile, [
      { key: "enemy_s", count: 9, action: 0, type: 1 },
      { key: "enemy_t", count: 2, action: 0, type: 3 },
    ]) === "TIMES" &&
      roundTypeOf(enemyFile, [{ key: "enemy_s", count: 1, action: 0, type: 1 }]) === "SPECIAL" &&
      roundTypeOf(enemyFile, [
        { key: "enemy_f", count: 2, action: 0, type: 2 },
        { key: "enemy_t", count: 2, action: 0, type: 3 },
      ]) === "FLY" &&
      pickedTypesOf(enemyFile, typedLive).join(",") === "FLY,TIMES,ELEMENT" &&
      pickedTypesOf(enemyFile, shortRounds).length === 0 &&
      marks[1] === "FLY" &&
      marks[15] === "ELEMENT" &&
      signature ===
        Array.from({ length: 15 }, (_, i) => `${i + 1}:${["FLY", "TIMES", "ELEMENT"][i % 3]}`).join("|") &&
      battleSignatureOf(enemyFile, shortRounds) === null &&
      composite.map((x) => `${x.key}:${x.count}`).join(",") === "enemy_a:3,enemy_b:1",
  );

  const rows = [
    {
      cells: [
        { id: "enemy_s", kind: "特训" },
        { id: "enemy_x", kind: "普通" },
      ],
    },
    {
      cells: [
        { id: "enemy_x", kind: "精英" },
        { id: "enemy_e", kind: "精英" },
        { id: "enemy_n", kind: "普通" },
        { id: "enemy_o", kind: "其他" },
      ],
    },
  ];
  const kinds = cardKindsOf(rows);
  const cards = roundCardsOf(
    [
      { key: "enemy_s", count: 1 },
      { key: "enemy_boss", count: 4 },
      { key: "enemy_e", count: 3 },
      { key: "enemy_n", count: 2 },
      { key: "enemy_o", count: 1 },
      { key: "enemy_zero", count: 0 },
    ],
    kinds,
    (id) => id === "enemy_boss",
    (id) => (id === "enemy_n" ? 7 : null),
  );
  check(
    "出怪卡：取最强类别、特殊→首领→精英→普通→其他、公式回退实测、0 只不画、不再有 big（ADR-0169）",
    kinds.get("enemy_x") === "elite" &&
      cards.map((c) => c.id).join(",") === "enemy_s,enemy_boss,enemy_e,enemy_n,enemy_o" &&
      cards[3].count === 7 &&
      cards[3].liveCount === 2 &&
      cards[3].src === "formula" &&
      cards[0].count === 1 &&
      cards.every((c) => !("big" in c)),
  );

  const stat = { enemyId: "enemy_a", maxHp: 100, atk: 10, def: 5, res: 10, n: 2 };
  const normalStat = enemyStatAnomalyOf(stat, 3, "甲", { hp: 100, atk: 10, def: 5, res: 10 });
  const offStat = enemyStatAnomalyOf(stat, 3, "甲", { hp: 200, atk: 20, def: 9, res: 20 });
  const badStat = enemyStatAnomalyOf({ ...stat, maxHp: 0, atk: 200 }, 3, "甲", null);
  check(
    "四维读数只报异常：对得上返回空、四格对不上都进同一行、读数不成立 / 图鉴缺失单独报（ADR-0101）",
    normalStat.length === 0 &&
      offStat.length === 1 &&
      offStat[0].line.includes("和图鉴对不上") &&
      offStat[0].line.includes("生命 100 / 预测 200") &&
      offStat[0].line.includes("攻击 10 / 预测 20") &&
      offStat[0].line.includes("防御 5 / 预测 9") &&
      offStat[0].line.includes("法抗 10 / 预测 20") &&
      badStat.length === 1 &&
      badStat[0].line.includes("读数不成立") &&
      badStat[0].line.includes("图鉴里没有这只"),
  );
}

check(
  "自选（DIY）精英化后缀 + 同名棋子合并标注（ADR-0115 / ADR-0116 §8）",
  // 后缀归一（`_a` squad ↔ `_b` 板）在 chessIdentity.ts，行为见「棋子身份：每玩家 DIY 归一…」；
  // `×N` 的计数口径（charCopiesOf）在 hudOutput.ts，由「输出投影·记录页…」的行为断言守着
  /×\{\{ r\.copies \}\}/.test(hudSrc) &&
    /×\{\{ c\.copies \}\}/.test(hudSrc),
);
check(
  "首领全量输出（ADR-0116 §8）：改读 charAdvancedStats + 记录页「全量」段",
  // 读 `BattleStats.charAdvancedStats`（每名干员总输出），负值取绝对值；逐事件那条线保留但恒空
  /fn read_char_output/.test(mem) &&
    /stats \+ 0x30/.test(mem) &&
    /raw\.abs\(\)/.test(mem) &&
    /pub struct LiveCharOutput/.test(mem) &&
    /pub char_output: Vec<LiveCharOutput>/.test(mem) &&
    /fn note_char_output/.test(mem) &&
    /pub struct RecCharOutput/.test(mem) &&
    /pub char_output: Vec<RecCharOutput>/.test(mem) &&
    /fn poll_log_pairs/.test(mem) &&
    /pub battle_pairs: Vec<LiveDamagePair>/.test(mem) &&
    /class="rec-boss-all"/.test(hudSrc) &&
    /总输出（含小怪）/.test(hudSrc) &&
    // 记录页只留首领回合的输出；每回合的实时输出在实况窗「输出」卡
    // （落盘口径已改成「每回合都留」，因为要带伤害类型分桶 —— ADR-0136）
    /ADR-0136/.test(mem) &&
    /class="hud-output ia-section"/.test(hudSrc) &&
    /const liveOutputRows = computed/.test(hudSrc) &&
    /id: "output"/.test(read("src", "hudSections.ts")) &&
    /charOutput\?: LiveCharOutput\[\]/.test(read("src", "liveRounds.ts")) &&
    /charOutput\?: RecCharOutput\[\]/.test(read("src", "liveRounds.ts")) &&
    // 14/15 过滤与 charOutput 回路在 hudOutput.ts：由「输出投影·记录页…」行为断言守着
    /ADR-0204/.test(read("src", "hudOutput.ts")),
);
check(
  "输出表并入召唤物/装置，并与游戏榜单对账（ADR-0203）",
  // 非 `char_` 键不再整行丢：召唤物按 `token_<数字>_<代号>_` 并回召唤者，认不出的自己一行
  /fn token_owner_code/.test(mem) &&
    /fn char_code/.test(mem) &&
    /fn merge_by_type/.test(mem) &&
    /summon: f64/.test(mem) &&
    /pub summon: f64/.test(mem) &&
    // 两条对账日志：整张表的原键、以及「表合计 vs 榜单我自己那几行」
    /\[charraw\] R\{round\} n=\{\}/.test(mem) &&
    /\[outgap\] R\{round\} self=P\{self_idx\}/.test(mem) &&
    // 前端：召唤物尾巴 + 兜底行名字在 hudOutput.ts，由「输出投影·实况：召唤物 / 装置…」
    // 行为断言守着；「我方」小标题的口径说明仍在 HudApp 模板
    /outputScopeTip/.test(hudSrc) &&
    /summon\?: number/.test(read("src", "liveRounds.ts")),
);

check(
  "伤害累加口径写进注释、领袖血条比例留档（ADR-0204 / ADR-0223）",
  // 伤害累加口径落在代码注释上：只统计来源是己方干员的伤害，召唤物 / 装置 / 环境 / 持续伤害不建键
  /只统计\*\*来源是己方干员\*\*/.test(mem) &&
    /召唤物 \/ 装置 \/ 环境 \/ 持续伤害/.test(mem) &&
    // 血条：`AutoChessBattleStatusDataModel + 0x40` → `BossBattleRoundStatus + 0x1c`
    /fn boss_hp_ratio_of/.test(mem) &&
    /model \+ 0x40/.test(mem) &&
    /st \+ 0x1c/.test(mem) &&
    /boss_hp_ratio: -1\.0/.test(mem) &&
    /血条左=/.test(mem) &&
    // 血条比例仍在 LiveStatus 读（留档 / 对账），但界面不画那三行（ADR-0223）
    /bossHpRatio\?: number/.test(read("src", "liveRounds.ts")) &&
    /pub ratio: Option<f32>/.test(mem) &&
    // 上行取证（ADR-0204 §9）：不认识的上行帧留十六进制，离线按 step action 布局解
    /fn note_up_raw/.test(read("src-tauri", "src", "netsniff.rs")) &&
    /\[upraw\] id=\{id\} len=\{\} hex=\{hex\}/.test(read("src-tauri", "src", "netsniff.rs")) &&
    // 上行 `341` 解出来的「每一下领袖伤害」：按 (player, inst) 累加，按回合归并（ADR-0204 §10）
    /const ID_STEP_ACTION: u32 = 341/.test(read("src-tauri", "src", "netsniff.rs")) &&
    /fn on_step_action/.test(read("src-tauri", "src", "netsniff.rs")) &&
    /pub fn take_boss_hits/.test(read("src-tauri", "src", "netsniff.rs")) &&
    /fn drain_boss_hits/.test(mem) &&
    /\[bosshit\] R\{round\}/.test(mem) &&
    /pub boss_hits: Vec<LiveBossHit>/.test(mem) &&
    /bossHits\?: LiveBossHit\[\]/.test(read("src", "liveRounds.ts")) &&
    /bossHitMine/.test(read("src", "hudOutput.ts")) &&
    // 首领回合输出卡改用上行（ADR-0204 §12）：模板标题停留，分支口径在 hudOutput.ts
    /const liveOutputLabel = computed/.test(hudSrc) &&
    // 每击伤害直方图：桶边界 + 结算那拍一行 `[bosshist]`
    /pub const HIT_EDGES/.test(read("src-tauri", "src", "netsniff.rs")) &&
    /\[bosshist\] R\{round\} P\{\}#\{\}/.test(mem) &&
    // 领袖倒下后客户端还在报的那几秒不计（ADR-0204 §14）
    /fn boss_died/.test(mem) &&
    /倒后丢\{dropped\}/.test(mem) &&
    // 服务端「每人领袖伤害」当锚（ADR-0204 §16）+ 形状样本 / TCP 空洞探针
    /pub boss_damage: i32/.test(mem) &&
    /p as usize \+ 0x34/.test(mem) &&
    /pub boss_server_damage: Vec<RecBossServerDamage>/.test(mem) &&
    /\[shapes\] R\{round\} gaps=\{\}/.test(mem) &&
    // 记录页「我方输出」默认对领袖 + 设置可切回含小怪（ADR-0204 §17）
    /pub struct RecBossHit/.test(mem) &&
    /pub boss_hits: Vec<RecBossHit>/.test(mem) &&
    /fn absorb_boss_hits/.test(mem) &&
    /pub record_output_total: bool/.test(read("src-tauri", "src", "config.rs")) &&
    /recordOutputTotal\?: boolean/.test(read("src", "types.ts")) &&
    /const recOutputBoss = computed/.test(hudSrc) &&
    /config\.recordOutputTotal === true/.test(hudSrc) &&
    // 输出卡不再出现「残留行」（ADR-0204 §18）：上行跨回合的击一律丢 + 前端基线只收能验归属的键
    /static BOSS_STALE_DROPPED/.test(mem) &&
    /跨回合丢\{stale\}/.test(mem) &&
    /fn take_boss_flush/.test(mem) &&
    /跨回合回\{rollback\}/.test(mem) &&
    /prev_skill/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /stale_skill/.test(read("src-tauri", "src", "memrounds.rs")) &&
    /shownIds=\[/.test(hudSrc) &&
    /board=\[\$\{boardIds\.join/.test(hudSrc) &&
    // 榜单前三 / 同名实例 / DIY / 基线 / 记录默认对领袖的运行时口径已搬进 hudOutput.ts，
    // 由「输出投影·…」行为断言守着（ADR-0204 §12 / §13 / §15 / §17 / §18 / §20）
    /ADR-0204/.test(read("src", "hudOutput.ts")),
);

check(
  "输出统计只认自己那条战斗状态 + 只算场上（ADR-0123）",
  // 内存侧：按 `selfPlayerIndex@0x38` 在自己那份字典里挑，不再取「第一条」
  /fn self_battle_status/.test(mem) &&
    /fn dict_int_entries/.test(mem) &&
    /rd_i32\(h, center \+ 0x38\)/.test(mem) &&
    /fn char_source_diag/.test(mem) &&
    /pick=\{pick\} keys=\[/.test(mem) &&
    // 同一回合里空表按住上一拍
    // 同一回合里空表按住上一份（跨重扫活下来的东西必须在静态里：`poll()` 会被重扫重新进来）
    /static LAST_CHAR_OUTPUT: Mutex<\(i32, i32, Vec<LiveCharOutput>\)>/.test(mem) &&
    /g\.0 == seed_now && g\.1 == st\.round/.test(mem) &&
    // 前端：`×N` 只按自己场上数；实况卡也只画自己的干员（ADR-0216）
    // （field / charCopiesOf / 过滤口径在 hudOutput.ts，由「输出投影·实况…」行为断言守着）
    !/bd-ally/.test(hudSrc) &&
    // 记录页也不再画「联防」：那一段只留自己的干员（ADR-0145）
    !/class="rec-bd-ally">联防</.test(hudSrc) &&
    // 看队友视角时停读输出表（否则客户端把他那场的统计塞进来）
    /fn view_player_index/.test(mem) &&
    /let spectating = spectating_now\(self_idx, view_idx\)/.test(mem) &&
    /pub view_index: i32/.test(mem) &&
    /viewIndex\?: number/.test(read("src", "liveRounds.ts")) &&
    // DataCenter 临时读不到时沿用上一次那份（类名 + seed 都验过）
    /static LAST_CENTER: Mutex<Option<\(usize, u64\)>>/.test(mem) &&
    /last_center_set\(\(a, c\.center_class\)\)/.test(mem) &&
    // 备战 / 结算期间不清屏：挂着上一场那份 + 它自己的回合号
    /pub char_output_round: i32/.test(mem) &&
    /st\.char_output_round = g\.1/.test(mem) &&
    /note_char_output\(st\.char_output_round/.test(mem) &&
    /charOutputRound\?: number/.test(read("src", "liveRounds.ts")) &&
    /liveOutputRound/.test(hudSrc) &&
    /\[output-ui\]/.test(hudSrc),
);
check(
  "相机读数带年龄 + 丢地址先从插件恢复（ADR-0125）",
  // ① 档位读在「地址没认出来」之前（否则重扫 16 s 期间档位是旧值）
  /let plug_now = CAM_PLUGIN\.load/.test(mem) &&
    /if CAM_ADDR\.load\(Ordering::SeqCst\) == 0 \{/.test(mem) &&
    mem.indexOf("let plug_now = CAM_PLUGIN.load") <
      mem.indexOf("if CAM_ADDR.load(Ordering::SeqCst) == 0 {") &&
    // ② 三拍才认死 + 免重扫恢复
    /static CAM_MISSES/.test(mem) &&
    /if CAM_MISSES\.fetch_add\(1, Ordering::SeqCst\) < 5 \{/.test(mem) &&
    /fn camera_from_plugin/.test(mem) &&
    /Some\(\(ca, ccls\)\) => \{/.test(mem) &&
    /rd_u64\(h, plug \+ 0x18\)/.test(mem) &&
    /rd_u64\(h, ca \+ 0xC8\)\? as usize != plug/.test(mem) &&
    // ③ 新鲜度：进度量 + 命令 + 前端门限 + 截图 JSON 字段
    /static CAM_SEEN_MS/.test(mem) &&
    /pub fn camera_age_ms/.test(mem) &&
    /fn camera_age\(\) -> Option<u64>/.test(read("src-tauri/src", "lib.rs")) &&
    /camera_age,/.test(read("src-tauri/src", "lib.rs")) &&
    /cameraAge: \(\) => invoke<number \| null>\("camera_age"\)/.test(read("src", "api.ts")) &&
    /const CAM_STALE_MS = 3000/.test(hudSrc) &&
    /staleMs: CAM_STALE_MS/.test(hudSrc) &&
    /poseAgeMs: cameraAge\.value/.test(hudSrc) &&
    /poseAge=\$\{cameraAge\.value \?\? "-"\}/.test(hudSrc) &&
    // ④ 换进程清缓存
    /fn camera_probe_reset\(\)/.test(mem) &&
    /camera_probe_reset\(\);\s*\n\s*continue;/.test(mem) &&
    // ⑤ 定位失败退避 + 进对局催一次
    /static CAM_BACKOFF_MS/.test(mem) &&
    /let wait = if CAM_IN_MATCH/.test(mem) &&
    /\(wait \* 2\)\.min\(300_000\)/.test(mem) &&
    /pub fn camera_probe_poke\(\)/.test(mem) &&
    /if !WAS_IN_MATCH\.swap\(true, Ordering::Relaxed\) \{/.test(mem) &&
    /matches!\(status\.as_ref\(\)\.map\(\|s\| s\.state\), Some\(3\.\.=5\)\)/.test(mem) &&
    /static CAM_IN_MATCH/.test(mem) &&
    /\.min\(30_000\)/.test(mem) &&
    // 看队友时把四条字典都摊开写一行（ADR-0127）
    /fn char_source_entries/.test(mem) &&
    /\[selfdict-all\] R\{round\} view=P\{view\}/.test(mem) &&
    /fn battle_logger_of/.test(mem) &&
    /fn char_output_of_logger/.test(mem) &&
    // 丢地址时不再把位姿清成 `null`（旧值 + 年龄比 `null` 信息量大）
    !/CAM_ADDR\.store\(0, Ordering::SeqCst\);\s*\n\s*CAM_LAST_TRY_MS\.store\(0, Ordering::SeqCst\);\s*\n\s*CAM_MISSES\.store\(0, Ordering::SeqCst\);\s*\n\s*crate::log_line[\s\S]{0,200}clear_camera_pose\(\)/.test(
      mem,
    ),
);

check(
  "扫堆身份不再依赖排期行：场景 / 状态 / 根对象 / 本局信息（ADR-0209）",
  /f\.scene_addr\.is_some\(\)\s*\n\s*\|\| f\.status_addr\.is_some\(\)\s*\n\s*\|\| f\.battle_scene\.is_some\(\)\s*\n\s*\|\| f\.center\.is_some\(\)/.test(mem) &&
    /fn hint_enough\(want_status: bool, has_status: bool, has_identity: bool\)/.test(mem) &&
    /ADR-0209/.test(read("docs/adr", "0209-delete-old-schedule-path.md")),
);
check(
  "整局排期从 LoadingReadyUp 一次定稿：接线与入口（ADR-0208，行为归 snapshot 单测）",
  /fn try_lru_schedule/.test(mem) &&
    /AutoChessBattleSceneLoadingReadyUp/.test(mem) &&
    /fn read_round_info_list/.test(mem) &&
    /LoadingReadyUp 整局一次定稿/.test(mem) &&
    /\[lru\] 尝试#/.test(mem) &&
    /try_lru_schedule\(app, h, &auth, cur_round\)/.test(mem) &&
    /Some\(2\.\.=6\)/.test(mem) &&
    /ADR-0208/.test(read("docs/adr", "0208-round-schedule-freeze-from-loading-ready-up.md")),
);
check(
  "每回合写一行排期原文，便于查出怪读错（ADR-0131）",
  /\[schedule\] R\{cur_round\} seed=\{\} n=\{\}/.test(mem) &&
    /LAST_SCHED_ROUND/.test(mem) &&
    /let rows = s\.rounds\.get\(&\(cur_round as u32\)\)/.test(mem) &&
    /只增不减/.test(read("docs/adr", "0131-schedule-trace-per-round.md")),
);
check(
  "击杀数读 `enemyStats`，不读恒 0 的 `killedEnemiesCnt`（ADR-0130）",
  /fn read_enemy_counters/.test(mem) &&
    /stats \+ 0x20/.test(mem) &&
    /id\.starts_with\("enemy_"\)/.test(mem) &&
    /0 if !bad => kills \+= cnt/.test(mem) &&
    /2 => escapes \+= cnt/.test(mem) &&
    /\[enemystats\] R\{round\}/.test(mem) &&
    /pub kills: i32/.test(mem) &&
    /st\.kills = r\.0/.test(mem) &&
    /kills\?: number/.test(read("src", "liveRounds.ts")) &&
    /击杀 \$\{st\.kills\}/.test(read("src", "liveRounds.ts")) &&
    /旧的击杀计数|从不写|恒 0/.test(read("docs/adr", "0130-kills-from-enemy-stats.md")),
);
check(
  "联防阶段（state 5 = HELP_BATTLE）不画输出卡（ADR-0129）",
  /const inHelpBattle = computed\(\(\) => live\.value\?\.status\?\.state === 5\)/.test(hudSrc) &&
    // 合并后的输出卡（ADR-0176）：我方那截在联防阶段仍然不画
    /<template v-if="liveOutputRows\.length && !inHelpBattle">/.test(hudSrc) &&
    // 结构探针：`CharAdvancedStats` 那些字段要按 dump 的偏移试着读，并留原始字
    /fn log_char_advanced/.test(mem) &&
    /\[charadv\] R\{round\}/.test(mem) &&
    /联防阶段/.test(read("docs/adr", "0129-help-battle-hides-output-card.md")) &&
    /不画/.test(read("docs/adr", "0129-help-battle-hides-output-card.md")),
);
check(
  "切视角不会给输出卡添「联防」行（ADR-0128）",
  // 前端：回合基线过滤 + 整表不是自己时按住 —— 口径在 hudOutput.ts，
  // 由「输出投影·实况：回合基线只放行…」「…布阵读到后立即收紧…」「…整张表都不是我的…」守着
  /export function createOutputProjection/.test(read("src", "hudOutput.ts")) &&
    /const liveProjection = computed/.test(hudSrc) &&
    // Rust：`view == 0` 不再等于「回到自己」
    /fn spectating_now\(/.test(mem) &&
    /let spectating = spectating_now\(self_idx, view_idx\)/.test(mem) &&
    /now\.saturating_sub\(ts\) < 30_000/.test(mem) &&
    // 口径：联防是阶段，不挂在回合号上
    /联防是「有人漏怪、有人没漏」/.test(read("docs/adr", "0128-spectate-rows-are-not-joint-defense.md")),
);
check(
  "底图四角与场地相关，屏幕投影另走解析投影（ADR-0126 / ADR-0199）",
  // m06-1 的四角是拿三档实机截图反解过的（旧手点值右上角偏 16 px）
  /"m06-1": \[254, 114, 720, 110, 756, 317, 220, 316\]/.test(calibSrc) &&
    /"m10-1": \[255, 119, 713, 112, 752, 311, 221, 316\]/.test(calibSrc) &&
    /"m05-1": \[264, 115, 712, 109, 755, 320, 226, 315\]/.test(calibSrc) &&
    // 相位单应已整组下线，别再按场地复制出一堆
    !/export const ACT3_OVERLAY_HOMOGRAPHY/.test(calibSrc) &&
    // ADR-0126 里那两条口径要留着：场地相关 / 机位无关
    /场地无关/.test(read("docs/adr", "0126-phase-homography-is-stage-independent.md")) &&
    /场地相关/.test(read("docs/adr", "0126-phase-homography-is-stage-independent.md")),
);

// ── 相位按相机档位枚举判定，没有单应的视角不画（ADR-0139）──
// 2026-12-09 复盘：28 次开覆盖层，按位姿查表 12 次认不出 → 一律兜底「商店开」，商店关时画错档。
{
  const hud = read("src", "components", "HudApp.vue");
  const adr = read("docs/adr", "0139-phase-by-camera-position-type.md");
  // 档位 → 相位的分组表：三档相位 + 无单应（null），边界必须是实测的那几条
  const groups = [...hud.matchAll(/\{ from: (\d+), to: (\d+), name: "[^"]+", phase: ("[^"]+"|null) \}/g)].map(
    (m) => [Number(m[1]), Number(m[2]), m[3] === "null" ? null : m[3].slice(1, -1)],
  );
  const has = (from, to, phase) =>
    groups.some(([f, t, p]) => f === from && t === to && p === phase);
  check(
    "相机档位 → 相位表（ADR-0139）：HAND/SHOP/BATTLE_SELF 三组 + 敌人/助战/首领战/自定义四类无单应",
    groups.length === 10 &&
      has(1, 4, "prep_shop_closed") &&
      has(5, 8, "prep_shop_open") &&
      has(13, 16, "prep_shop_closed") &&
      has(17, 20, "prep_shop_open") &&
      has(23, 26, "battle") &&
      has(9, 12, null) &&
      has(21, 22, null) &&
      has(27, 29, null) &&
      has(30, 35, null) &&
      has(36, 36, null) &&
      /PositionType/.test(hud) &&
      /ADR-0139/.test(hud),
    groups.map((g) => `${g[0]}..${g[1]}=${g[2]}`).join(" "),
  );
  // 判定顺序：档位在前，位姿/state 只在「档位没读到」时用
  const phaseBody = /function phaseDecision\(\)([\s\S]*?\n\})/.exec(hud)?.[1] ?? "";
  check(
    "档位优先，state → 商店开 兜底（ADR-0139 / ADR-0199）",
    /const byType = phaseFromPosType\(cameraPosType\.value\);\s*\n\s*if \(byType !== undefined\) return \{ phase: byType, from: "posType" \};/.test(phaseBody) &&
      phaseBody.indexOf("phaseFromPosType") < phaseBody.indexOf("prep_shop_open"),
  );
  check(
    "没有解析投影输入就不画：payload 返回 null，并各写一行（ADR-0199 / ADR-0194）",
    /async function overlayPayloadFor\(\s*id: string,?\s*\)[\s\S]*?await projectionNow\("route"\)/.test(hud) &&
      /\[route\] 这一档视角没有机位单，不画/.test(hud) &&
      /\[route-test\] 这一档视角没有机位单，不画/.test(hud) &&
      /\$\{what\}\] 解析投影缺/.test(hud) &&
      !/const payload = await overlayPayloadFor\(id\);\s*\n\s*if \(!payload\) return;/.test(hud),
  );
  check(
    "截图 JSON 带 posTypeName 与相位；「无机位单」提示已删（ADR-0199）",
    /posTypeName: posTypeLabel\(cameraPosType\.value\)/.test(hud) &&
      /phase: overlayPhase\(\) \?\? "none"/.test(hud) &&
      !/phaseHint/.test(hud),
  );
  check(
    "ADR-0139 记了枚举序数表与「位姿跨局平移」的证据，且 0081 / 0086 都标了被取代（文档可对账）",
    /无机位单/.test(adr) &&
      /跨局|平移/.test(adr) &&
      /ADR-0139/.test(read("docs/adr", "0081-camera-position-type-shop.md")) &&
      /ADR-0139/.test(read("docs/adr", "0086-phase-by-camera-pose.md")),
  );
  // 转储页也要跟着改：相位/档位/判定来源/位姿年龄摊在 `▌机位` 一段里，判定不重算
  const dbg = read("src", "hudDebug.ts");
  check(
    "内存转储 `▌相机`：档位 + 位姿 + 读数年龄（ADR-0199 / ADR-0049）",
    /export type PhaseKey = "prep_shop_closed" \| "prep_shop_open" \| "battle";/.test(dbg) &&
      /export interface DebugCamera \{/.test(dbg) &&
      /function cameraLines\(out: string\[\], cam: DebugCamera\): void/.test(dbg) &&
      /out\.push\("▌相机"\)/.test(dbg) &&
      !/▌机位/.test(dbg) &&
      !/无机位单/.test(dbg) &&
      /if \(input\.camera\) cameraLines\(out, input\.camera\);/.test(dbg) &&
      // 判定只有界面那一份：转储收「已算好的」,不自己再算一遍
      /const cameraDump = computed\(\(\) => \{/.test(hud) &&
      /const d = phaseDecision\(\);/.test(hud) &&
      /camera: cameraDump\.value/.test(hud) &&
      /function phaseDecision\(\): \{ phase: PhaseKey \| null; from: PhaseSource \}/.test(hud) &&
      /from: "posType"/.test(hud) &&
      /from: "fallback"/.test(hud) &&
      // 实时：转储与相机行每 1 s 取一次读数，撞上点击共用同一次读
      /const CAM_POLL_MS = 1000;/.test(hud) &&
      /window\.setInterval\(\(\) => void refreshCameraState\(\), CAM_POLL_MS\)/.test(hud) &&
      /let camInflight: Promise<void> \| null = null;/.test(hud) &&
      /if \(camInflight\) return camInflight;/.test(hud),
  );
}

// ── 实况窗四处文案 / 版式收口（ADR-0140）──
// ① 悬赏选卡写「待选」；② 特训名正文白、已完成只压图标与计数；③ 首领两列时四维钉两列；
// ④ 悬停的「伤害构成」剔掉治疗（原始六格照旧落盘）。
{
  const hud = read("src", "components", "HudApp.vue");
  const adr = read("docs/adr", "0140-live-window-text-and-layout.md");
  check(
    "悬赏「选卡」那一行：写「待选」+ 冒号式 `N 号：名称`，字符串里不再出现「还没选」（ADR-0140）",
    /: "待选",/.test(hud) &&
      /: "待选"\}/.test(hud) &&
      /\{\{ p\.uid \}\} 号：\{\{ p\.title \}\}/.test(hud) &&
      !/\{\{ p\.uid \}\} 号 · \{\{ p\.title \}\}/.test(hud) &&
      !/"还没选"/.test(hud) &&
      /待选/.test(adr),
  );
  check(
    "出现回合：特训名用正文白，已完成只压暗图标与计数（ADR-0140 取代 ADR-0095 的整格 50%）",
    /\.count-name \{[\s\S]{0,200}?color: var\(--ak-text\);/.test(hud) &&
      /\.count-item\.done :deep\(\.hud-ico\),\s*\n\.count-item\.done \.count-num \{\s*\n\s*opacity: 0\.55;/.test(
        hud,
      ) &&
      !/\.count-item\.done \{\s*\n\s*opacity/.test(hud),
  );
  check(
    "首领两列布局（隐藏回合）时四维钉两列 = 两行；单卡仍是 auto-fit 四列（ADR-0140）",
    /class="st-bosses" :class="\{ two: hiddenBossRevealed \}"/.test(hud) &&
      /\.st-boss-stats \{[\s\S]{0,140}?repeat\(auto-fit, minmax\(62px, 1fr\)\)/.test(hud) &&
      /\.st-bosses\.two \.st-boss-stats \{\s*\n\s*grid-template-columns: repeat\(2, minmax\(0, 1fr\)\);/.test(
        hud,
      ),
  );
  check(
    "伤害构成：六格原始数据照旧读与落盘；上屏剔治疗见输出行为断言（ADR-0140 / ADR-0136）",
    /const DAMAGE_TYPE_SLOTS: usize = 6;/.test(read("src-tauri", "src", "memrounds.rs")) &&
      /ADR-0140/.test(adr),
  );
}

// ── charAdvancedStats 的三个 List：值类型元素必须从 `_items` 解一层（ADR-0135）──
{
  const src = read("src-tauri", "src", "memrounds.rs");
  check(
    "`[charadv]` 的 elem/ep/type 三个 List 先解 `_items@0x10` 再读元素（ADR-0135）",
    /let list_data = \|o: usize\| -> usize \{/.test(src) &&
      /w::rd_u64\(h, lp \+ 0x10\)\.unwrap_or\(0\) as usize/.test(src) &&
      /let arr = list_data\(o\);/.test(src) &&
      /ADR-0135/.test(src) &&
      !/rd_f32\(h, p \+ 0x20 \+ i as usize \* 4\)/.test(src),
  );
}

// ── 伤害类型分桶：只进悬停 + 落盘（ADR-0136）──
{
  const src = read("src-tauri", "src", "memrounds.rs");
  const hud = read("src", "components", "HudApp.vue");
  const ts = read("src", "liveRounds.ts");
  check(
    "伤害类型分桶（ADR-0136）：六格按 DamageType 读、只加进悬停、每回合都落盘",
    // 读法：先解 `_items`，固定六格
    /const DAMAGE_TYPE_SLOTS: usize = 6;/.test(src) &&
      /fn list_f32_of\(h: w::Handle, obj: usize, off: usize, n: usize\) -> Vec<f32>/.test(src) &&
      /let by_type = list_f32_of\(h, val as usize, 0x38, DAMAGE_TYPE_SLOTS\);/.test(src) &&
      /pub by_type: Vec<f32>/.test(src) &&
      // 落盘字段 + 每回合都留（不再只留 14/15）
      /pub by_type: Vec<f32>,/.test(src) &&
      /if rows\.is_empty\(\) \|\| round <= 0 \{\s*\n\s*return;/.test(src) &&
      /by_type: by_type\.clone\(\)/.test(src) &&
      // 前端：类型 + 悬停后缀口径见输出行为断言；图表标签只在 ADR-0220 / 0221 的悬停卡里
      /byType\?: number\[\];/.test(ts) &&
      /class="dmg-tip"/.test(hud) &&
      /<span class="rdt-chart-title">伤害构成<\/span>/.test(hud) &&
      /ADR-0136/.test(read("docs/adr", "0136-damage-split-in-hover-and-record.md")),
  );
}

// ── 伤害统计图表悬停：记录页 + 实况输出卡（ADR-0220 / ADR-0221）──
{
  const hud = read("src", "components", "HudApp.vue");
  const src = read("src", "hudOutput.ts");
  check(
    "伤害悬停 C：记录页与实况输出卡共用 fixed 图表卡；榜单前三不再带悬停（ADR-0220 / ADR-0221）",
    /const dmgTip = ref/.test(hud) &&
      /function showDmgTip/.test(hud) &&
      /class="dmg-tip"/.test(hud) &&
      /@pointerenter="showDmgTip\(\$event, c, g\.round, recOutputBoss, '占我方'\)"/.test(hud) &&
      /@pointerleave="hideDmgTip"/.test(hud) &&
      /:title="c\.dmgSlices\.length \? undefined : c\.tip"/.test(hud) &&
      /function showLiveDmgTip/.test(hud) &&
      /@pointerenter="showLiveDmgTip\(\$event, r\)"/.test(hud) &&
      /:title="r\.dmgSlices\.length \? undefined : r\.tip"/.test(hud) &&
      /class="rdt-chart-title">伤害构成/.test(hud) &&
      /\.rdt-track/.test(hud) &&
      /pointer-events: none;/.test(hud) &&
      /export function dmgSlicesOf/.test(src) &&
      /dmgSlicesOf\(split\.get/.test(src) &&
      /ADR-0220/.test(hud) &&
      /ADR-0221/.test(hud) &&
      !/:title="it\.tip"/.test(hud) &&
      !/占领袖总生命/.test(hud) &&
      !/占全队伤害/.test(hud),
  );
}

// ── 结算称号（ADR-0192）：18 项表 + 历史详情输出区下方单独一段 + 探针补写 ──
{
  const hud = read("src", "components", "HudApp.vue");
  const catalog = read("src", "titleCatalog.ts");
  const src = read("src-tauri", "src", "memrounds.rs");
  const bossAt = hud.indexOf('class="rec-boss"');
  const titlesAt = hud.indexOf('class="rec-titles"');
  check(
    "结算称号：18 项表 + 历史详情输出下方单独一段 + 结算探针补写（ADR-0192）",
    (catalog.match(/id: "comment_/g) ?? []).length === 18 &&
      (catalog.match(/    cond: /g) ?? []).length === 18 &&
      /获得条件/.test(hud) &&
      /export function titleByPic/.test(catalog) &&
      /export function titleById/.test(catalog) &&
      /const histTitleGroups = computed/.test(hud) &&
      titlesAt > 0 &&
      bossAt > 0 &&
      titlesAt > bossAt &&
      titlesAt < hud.indexOf('class="rec-cards rec-cards-scroll"') &&
      /pub struct RecTitle/.test(src) &&
      /pub titles: Vec<RecTitle>/.test(src) &&
      /fn read_settle_titles/.test(src) &&
      /fn settle_title_classes/.test(src) &&
      /fn spawn_title_class_warmup/.test(src) &&
      /fn read_settle_titles_from_team_info/.test(src) &&
      /fn spawn_settle_titles_probe/.test(src) &&
      /fn patch_saved_titles/.test(src) &&
      /"AutoChessSettleGameTeamViewModel"/.test(src) &&
      /titleList/.test(src),
  );
}

// ── 「盟约层数整张全 0」的重扫必须换对象（ADR-0138）──
// 提示窗口就是刚被否掉那份所在的区段：先扫提示必然又捡回它（2026-12-09 18:03~18:11 连撞五次）。
{
  const src = read("src-tauri", "src", "memrounds.rs");
  check(
    "层数全 0 的重扫：跳过提示档走全量 + 临时挡掉那份地址 + `[scan]` 记选中地址（ADR-0138）",
    /let zero_bonds_scan = last_why\(\)\.contains\("盟约层数整张全 0"\);/.test(src) &&
      /let scan_hint: &\[\(usize, usize\)\] = if zero_bonds_scan \{ &\[\] \} else \{ &hint \};/.test(src) &&
      /\|\| zero_bonds_scan\n/.test(src),
  );
  check(
    "层数全 0 时把那份状态对象临时挡掉（6 s），避免重扫捡回同一份（ADR-0138）",
    /static REJECTED_STATUS: Mutex<Option<\(usize, i32, u64\)>> = Mutex::new\(None\);/.test(src) &&
      /fn reject_status\(va: usize, round: i32\)/.test(src) &&
      /fn status_rejected\(va: usize, round: i32\) -> bool/.test(src) &&
      /reject_status\(status_va, round\);/.test(src) &&
      /if status_rejected\(va, pick_round\) \{/.test(src) &&
      /stat\.status_pick_addr = best_status\.as_ref\(\)\.map/.test(src),
  );
}

// ── 扫描线程死了必须留痕（ADR-0137 §6.7）──
// 2026-12-09 07:08 那局：worker 一进去就没了，日志一行都没有，界面上所有内存相关功能静默失效。
{
  const src = read("src-tauri", "src", "memrounds.rs");
  check(
    "扫描线程的生死都写进 app.log：启动 / 退出 / panic（ADR-0137）",
    /\[worker\] 启动（epoch=\{my_epoch\}）/.test(src) &&
      /\[worker\] 退出（epoch=\{my_epoch\}/.test(src) &&
      /\[worker\] 线程 panic：\{msg\}/.test(src) &&
      /fn panic_text\(payload: &\(dyn std::any::Any \+ Send\)\) -> String/.test(src) &&
      /std::panic::catch_unwind\(std::panic::AssertUnwindSafe\(\|\| \{\s*\n\s*worker\(&app, my_epoch\)/.test(src),
  );
}

// ── 重扫等待期照常推一拍（ADR-0134）──
// 表读不出来 ≠ 状态读不出来：那段 1 s 等待里必须还跑 poll，否则看板整段停在上一回合。
{
  const src = read("src-tauri", "src", "memrounds.rs");
  check(
    "重扫等待期照常推一拍：没扫到时不只 publish 旧快照，还用缓存跑一次 poll（ADR-0134）",
    /ADR-0134/.test(src) &&
      /if let Some\(c\) = cached\.as_mut\(\) \{\s*\n\s*\/\/[^\n]*\n\s*let _ = poll\(app, my_epoch, proc\.handle, c\);|if let Some\(c\) = cached\.as_mut\(\) \{\s*\n\s*let _ = poll\(app, my_epoch, proc\.handle, c\);/.test(
        src,
      ),
  );
}

// ── 服务端状态扫不到时的重扫阶梯（ADR-0133 → 计数阶梯已被 ADR-0137 的时间闸取代）──
// `[nostatus]` 这行与计数留着（它回答「这一趟扫回了什么」）；但「每 5 次才允许一次全量」
// 那条已经不在了 —— 现在先只找状态对象，找不到才退回完整重扫。
{
  const src = read("src-tauri", "src", "memrounds.rs");
  check(
    "服务端状态没扫到时：保留 `[nostatus]` 诊断 + 先只找状态对象（ADR-0133 / ADR-0137）",
    /let mut no_status_misses: u32 = 0;/.test(src) &&
      /\[nostatus\] 第 \{\} 次重扫/.test(src) &&
      /no_status_misses = no_status_misses\.saturating_add\(1\)/.test(src) &&
      /no_status_scan = last_why\(\)\.contains\("没扫到服务端状态"\)/.test(src) &&
      /\[status\] 只找状态对象命中/.test(src) &&
      !/no_status_misses % 5 == 4/.test(src) &&
      /ADR-0133/.test(src) &&
      /ADR-0137/.test(src),
  );
}

// ── 一次扫堆只读一遍：三类候选合并 + 字符串收全 + 全量按时间闸（ADR-0137）──
{
  const src = read("src-tauri", "src", "memrounds.rs");
  const scan_scope_start = src.indexOf("fn scan_scope(");
  const scan_start = src.indexOf("fn scan(\n", scan_scope_start);
  const body = src.slice(scan_scope_start, scan_start);
  check(
    "扫堆一遍过：三类判据合到同一遍读、字符串集合在全堆上收、区段按字节切、全量按时间闸（ADR-0137）",
    // 合并后的那一遍
    /struct Probes \{/.test(src) &&
      /fn probes_in\(/.test(src) &&
      /fn status_shape_at\(/.test(src) &&
      /fn runtime_shape_at\(/.test(src) &&
      /fn self_battle_shape_at\(/.test(src) &&
      /let mut probes = Probes::default\(\);/.test(body) &&
      // scan_scope 里只剩这一次候选遍历（旧的 hits_in / status_in 单遍调用不许回来）
      (body.match(/probes_in\(\s*h,\s*part/g) ?? []).length === 1 &&
      !/for_each_chunk\(handle, scope, \|h, part\| status_in/.test(body) &&
      !/for_each_chunk\(handle, scope, \|h, part\| \{\s*hits_in/.test(body) &&
      // 字符串只在全堆上收
      /for_each_chunk\(handle, all, strings_in\)/.test(body) &&
      // 区段按字节切
      /let target = \(total \/ n\)\.max\(1\);/.test(src) &&
      // 全量按时间闸，不再按计数
      /const FULL_SCAN_GAP_MS: u64 = 3_000;/.test(src) &&
      !/identity_misses % 8 == 7/.test(src) &&
      // 状态对象单独找
      /fn find_status_only\(/.test(src) &&
      // 锚点只信本局对象：跨重扫留着、没有就从命中反推（2026-12-09 首局整局没扫到状态对象的那个坑）
      /let mut reuse_anchor: u64 = 0;/.test(src) &&
      /out\.anchor = cls;/.test(src) &&
      /锚=0x\{:X\}/.test(src) &&
      // 根对象 / DataCenter 跨重扫保留：`find_battle_scene` 一次全堆找两遍，约 7 s
      /let mut reuse_sd: Option<\(usize, u64\)> = None;/.test(src) &&
      /let mut reuse_center: Option<\(usize, u64\)> = None;/.test(src) &&
      /let sd = prev_sd/.test(src) &&
      // 选「本拍的状态对象」时先排除上一局那份（2026-12-09 02:40 那局接回旧地址 75 次、75 次被拒）
      (src.match(/if status_before_match\(\n\s*st\.state,/g) ?? []).length === 2 &&
      /chain_head: Option<\(i32, i32, i64\)>/.test(src) &&
      // 两个全堆搜索只留给全量档
      /if full_scope \{/.test(src) &&
      /if !full_scope \{/.test(src) &&
      // 反推锚点必须先验类名
      /&& w::class_name\(handle, cls\)\.is_some\(\)/.test(src) &&
      // 状态判据不依赖类指针范围：每槽直接过形状（第一关是 `u64@+0x18 == 1..=15`，极强）
      /if status_shape_at\(&buf, p\) && status_lists_plausible\(&buf, p\) \{/.test(src) &&
      /fn status_lists_plausible\(/.test(src) &&
      // 每类状态候选 64（客户端留多份克隆，8 个可能全是旧的）
      /if slot\.len\(\) < 64 \{/.test(src) &&
      // 状态没选出来时能分清「类名没对上」还是「对上了被丢」
      /状态名=\{\} 状态选=\{\}/.test(src) &&
      // 成本可见
      /\[scan\] \{\} 段=\{\}/.test(src) &&
      /ADR-0137/.test(read("docs/adr", "0137-single-pass-heap-scan.md")),
  );
}

// ── IL2CPP 契约：构建指纹（ADR-0201）──
// 契约拆两份：`il2cpp_contract.json` 只留 `build`，且**必须留在能被编到的位置** ——
// `memrounds.rs` 用 `include_str!` 把整份文件编进 exe。字段偏移表（31 类 / 217 字段）只在私有取证仓，
// 逐字段比对由那边的 `pnpm dump:check` 做；这里不引用它。
{
  const contract = exists("scripts", "il2cpp_contract.json")
    ? JSON.parse(read("scripts", "il2cpp_contract.json"))
    : null;
  const build = contract?.build ?? {};
  check(
    "IL2CPP 契约只剩构建指纹：类表与偏移不进公开仓",
    !!contract?._comment &&
      Object.keys(contract).sort().join(",") === "_comment,build" &&
      !("classes" in contract) &&
      !("partial" in contract) &&
      !/0x[0-9a-f]{3,}/i.test(contract._comment),
  );
  check(
    "构建指纹的键齐：客户端版本 / metadata 哈希 / 两处字节数 / metareg / 数据包口径",
    /^\d+\.\d+\.\d+$/.test(build.clientVersion ?? "") &&
      /^[0-9a-f]{64}$/.test(build.metadataSha256 ?? "") &&
      build.metadataBytes > 0 &&
      build.gameAssemblyBytes > 0 &&
      /^0x[0-9a-f]+$/.test(build.metareg ?? "") &&
      /^\d{6}$/.test(build.buildDate ?? "") &&
      /^act\d+[a-z]/.test(build.actId ?? "") &&
      /^\d{2}-\d{2}-\d{2}-\d{2}-\d{2}-\d{2}-/.test(build.dataVersion ?? ""),
  );
  // 这条是分仓的红线：`include_str!` 的路径一旦指到私有文件，公开仓直接编不过
  const memRs = read("src-tauri", "src", "memrounds.rs");
  check(
    "契约被 `include_str!` 编进 exe：路径指向公开仓那一份，且文件在",
    /include_str!\("\.\.\/\.\.\/scripts\/il2cpp_contract\.json"\)/.test(memRs) &&
      exists("scripts", "il2cpp_contract.json"),
  );
  // 私有取证仓里两份都在：字段表要自洽（偏移 ≥0x10、类数够、构建指纹同一版）
  if (exists("scripts", "il2cpp_contract.fields.json")) {
    const fields = JSON.parse(read("scripts", "il2cpp_contract.fields.json"));
    const badOffsets = [];
    for (const [cls, rows] of Object.entries(fields.classes ?? {})) {
      for (const [field, off] of Object.entries(rows)) {
        if (!/^0x[0-9a-f]+$/.test(off) || parseInt(off, 16) < 0x10) badOffsets.push(`${cls}.${field}=${off}`);
      }
    }
    check(
      "私有仓的字段表自洽：类数够、偏移都是 ≥0x10 的 0xNN",
      Object.keys(fields.classes ?? {}).length >= 20 && badOffsets.length === 0,
      badOffsets.slice(0, 3).join(", "),
    );
  }
}

// ── 状态对象协议锚点 + 类指针跨 HUD 重启缓存（ADR-0152）──
{
  const adr = read("docs/adr", "0152-status-protocol-anchor.md");
  const memRs = read("src-tauri", "src", "memrounds.rs");
  check(
    "状态对象走协议锚点（302/300 的 +0x18）、类指针跨 HUD 重启缓存（ADR-0152）",
    /static PROTO_CLASS/.test(memRs) &&
      /static ALLSTATE_CLASS/.test(memRs) &&
      /fn status_from_proto\(/.test(memRs) &&
      /fn class_from_names_split\(/.test(memRs) &&
      /const CLASS_CACHE_FILE: &str = "classes\.txt"/.test(memRs) &&
      /fn load_classes\(/.test(memRs) &&
      /\[proto\] 类指针从缓存读回/.test(memRs) &&
      /fn save_classes\(/.test(memRs) &&
      /协议=\{\}/.test(memRs) &&
      /proto_addr/.test(memRs) &&
      /协议锚点/.test(adr),
  );
}

// ── 漏怪里的召唤物按标识符补名（ADR-0153）──
{
  const adr = read("docs/adr", "0153-summon-enemy-name-by-identifier.md");
  const memRs = read("src-tauri", "src", "memrounds.rs");
  check(
    "召唤物按「实例号高 16 位 = extraEnemyIdentifier」补名，客户端 EscapedEnemyInfo 偏移改正（ADR-0153）",
    /fn summon_ident\(/.test(memRs) &&
      />> 16/.test(memRs) &&
      /fn summon_id_map\(/.test(memRs) &&
      /randomEnemyAttributeDict/.test(memRs) &&
      /AutoChessRandomEnemyAttributeData/.test(memRs) &&
      /e \+ 0x2C/.test(memRs) &&
      /summon_name\(/.test(memRs) &&
      /标识符|标识/.test(adr) &&
      /召唤者/.test(adr),
  );
}

// ── 历史记录三处：输出圆角 / 详情头禁用盟约 / 每回合出怪配置（ADR-0154）──
{
  const hud = read("src", "components", "HudApp.vue");
  const ts = read("src", "liveRounds.ts");
  const mh = read("src", "matchHistory.ts");
  const memRs = read("src-tauri", "src", "memrounds.rs");
  const adr = read("docs/adr", "0154-history-detail-bans-and-round-spawn.md");
  check(
    "历史记录输出补圆角：外框 8 / 行 5 / 头像 4，与信息窗薄卡同档（ADR-0154）",
    /\.rec-boss \{[\s\S]{0,900}?border-radius: 8px;/.test(hud) &&
      /\.rec-bd-item \{[\s\S]{0,300}?border-radius: 5px;/.test(hud) &&
      /\.rec-bd-face \{[\s\S]{0,300}?border-radius: 4px;/.test(hud) &&
      /ADR-0154/.test(adr),
  );
  check(
    "历史详情头盟约：实况窗那套圆盘网格、占满宽度、核心 / 附加两块、可用在前禁用在后（ADR-0154）",
    /const histBans = computed/.test(hud) &&
      /netScene\?\.bannedBonds/.test(hud) &&
      /scene\?\.bannedBonds/.test(hud) &&
      /hudRun\?\.bannedBonds/.test(hud) &&
      /const histBondGroups = computed/.test(hud) &&
      /bondGroupOf\(b\) === "core"/.test(hud) &&
      /title: "核心盟约"/.test(hud) &&
      /title: "附加盟约"/.test(hud) &&
      /g\.items\.sort\(\(a, b\) => Number\(a\.banned\) - Number\(b\.banned\)\)/.test(hud) &&
      /class="rdh-bonds"/.test(hud) &&
      /class="bond-title"/.test(hud) &&
      /class="bond-items"/.test(hud) &&
      /class="bond rdh-bond"/.test(hud) &&
      /:class="\{ banned: b\.banned \}"/.test(hud) &&
      /class="bond-disc"/.test(hud) &&
      /kind="bond"[\s\S]{0,200}?bondGlyphTransform\(b\.id\)/.test(hud) &&
      /kind="bond"[\s\S]{0,160}?:size="24"/.test(hud) &&
      /\.rdh-bonds \.bond-items \{[\s\S]{0,300}?minmax\(43px, 1fr\)/.test(hud) &&
      /\.rdh-bonds \.bond-disc \{[\s\S]{0,160}?width: 34px;/.test(hud) &&
      /\.rdh-bonds \.bond\.banned \.bond-disc \{[\s\S]{0,260}?--disc-fill: #2c403b;/.test(hud) &&
      /--bond-glyph: #cacccc;/.test(hud) &&
      /ADR-0154/.test(adr),
  );
  check(
    "历史每回合出怪配置：落盘 rounds（累计那份）+ 详情画在布阵上方（ADR-0154）",
    /fn saved_schedule_now\(\) -> BTreeMap<u32, Vec<LiveRound>>/.test(memRs) &&
      /rounds: saved_schedule_now\(\)/.test(memRs) &&
      /rounds: snap\.rounds\.clone\(\)/.test(memRs) &&
      /pub\(crate\) rounds: BTreeMap<u32, Vec<LiveRound>>/.test(
        read("src-tauri", "src", "settlement.rs"),
      ) &&
      /rounds\?: Record<string, LiveRoundEntry\[\]> \| null;/.test(mh) &&
      /export function compositionOfEntries\(/.test(ts) &&
      /function recSpawnOfRound\(round: number\)/.test(hud) &&
      /const histHasSchedule = computed/.test(hud) &&
      /class="ia-spawn"/.test(hud) &&
      /旧存档没有存出怪配置|没有存出怪配置/.test(hud) &&
      /ADR-0154/.test(adr),
  );
}

// ── 记录页删掉「悬赏」段，选卡改名「机变选择」（ADR-0155）──
{
  const adr = read("docs/adr", "0155-record-bounty-section-removed.md");
  const hud = read("src", "components", "HudApp.vue");
  const rec = read("src", "hudRecords.ts");
  check(
    "记录页删掉「悬赏」归属段、选卡改名「机变选择」；实况窗悬赏块不动（ADR-0155）",
    /机变选择/.test(hud) &&
      !/recBountiesOf/.test(hud) &&
      !/recBountyCard/.test(hud) &&
      !/bountiesOfOwner/.test(rec) &&
      !/bountyOwnersOf/.test(rec) &&
      /机变选择/.test(adr),
  );
}

// ── 漏怪去重只看「归属 + 实例号」（ADR-0156）──
{
  const adr = read("docs/adr", "0156-leak-dedupe-by-inst.md");
  const memRs = read("src-tauri", "src", "memrounds.rs");
  check(
    "漏怪去重只看 (归属, 实例号)、token 不参与身份（ADR-0156）",
    /fn 同一只怪不看_token_只记一条/.test(memRs) &&
      /身份只看 `\(归属, 实例号\)`/.test(memRs) &&
      /enemyInstId/.test(adr),
  );
}

// ── 构建指纹：exe 自报是哪个 commit 编的（ADR-0202）──
{
  const buildRs = read("src-tauri", "build.rs");
  const libRs = read("src-tauri/src", "lib.rs");
  const apiTs = read("src", "api.ts");
  const panel = read("src", "components", "HudSelfCheck.vue");
  const adr = read("docs/adr", "0202-build-fingerprint.md");
  check(
    "构建指纹（ADR-0202）：build.rs 注 SPH_BUILD_COMMIT / SPH_BUILD_TIME，git 读不到就退回 local（不 panic）",
    /rustc-env=SPH_BUILD_COMMIT=/.test(buildRs) &&
      /rustc-env=SPH_BUILD_TIME=/.test(buildRs) &&
      /rerun-if-env-changed=SPH_BUILD_COMMIT/.test(buildRs) &&
      /GITHUB_SHA/.test(buildRs) &&
      /"rev-parse", "--short=7", "HEAD"/.test(buildRs) &&
      /fn git_short\(\) -> Option<String>/.test(buildRs) &&
      /unwrap_or_else\(\|\| "local"\.to_string\(\)\)/.test(buildRs),
  );
  check(
    "构建指纹（ADR-0202）：自检回 build.commit / build.time，前端类型与面板底部都接上了",
    /"build": \{[\s\S]{0,160}env!\("SPH_BUILD_COMMIT"\)/.test(libRs) &&
      /env!\("SPH_BUILD_TIME"\)/.test(libRs) &&
      /build\?: \{ commit: string; time: string \}/.test(apiTs) &&
      /构建 \$\{b\.commit\}/.test(panel) &&
      /class="build"/.test(panel) &&
      /ADR-0202/.test(adr),
  );
}

// ── 发版流水线：tag 上由 CI 构建，数据包作发布资产（ADR-0201）──
{
  const adr = read("docs/adr", "0201-release-pipeline.md");
  const wf = read(".github", "workflows", "release.yml");
  const ci = read(".github", "workflows", "ci.yml");
  const dataSrc = read("scripts", "release-data.json");
  const data = JSON.parse(dataSrc);
  check(
    "发版工作流（ADR-0201）：tag + 干跑两个入口，取包 → 逐文件校验 → tauri build → checksums → 来源证明",
    /tags: \["v\*"\]/.test(wf) &&
      /workflow_dispatch/.test(wf) &&
      /attest-build-provenance/.test(wf) &&
      /scripts\/release-data\.json/.test(wf) &&
      /pnpm data:check/.test(wf) &&
      /pnpm tauri build/.test(wf) &&
      /pnpm checksums/.test(wf) &&
      !/run: cargo build/.test(wf) &&
      /ADR-0201/.test(adr),
  );
  check(
    "数据包身份（scripts/release-data.json）：tag / asset / sha256 三样俱全，URL 由工作流拼（不写死域名）",
    /^data-\d{6}$/.test(data.tag ?? "") &&
      /^hud-data-\d{6}\.zip$/.test(data.asset ?? "") &&
      /^[0-9a-f]{64}$/.test(data.sha256 ?? "") &&
      !/https?:\/\//.test(dataSrc),
  );
  check(
    "ci.yml 说明改了：发行包改由 tag 上的 release.yml 构建，不再写「不在 CI 里」",
    /release\.yml/.test(ci) && !/不产发行包|发行包（exe \+ 安装器）与发行版冒烟\*\*不在 CI 里\*\*/.test(ci),
  );
  // Release 正文写给人看：每个版本一份，工作流优先用它（自动生成那份是 commit 标题，玩家读不了）
  const version = JSON.parse(read("package.json")).version;
  const notesRel = `.github/release-notes/v${version}.md`;
  const hasNotes = exists(".github", "release-notes", `v${version}.md`);
  const notes = hasNotes ? read(".github", "release-notes", `v${version}.md`) : "";
  check(
    `Release 正文就绪（${notesRel}）：写了下载哪个、怎么核、风险自担，工作流优先用它`,
    hasNotes &&
      /--notes-file/.test(wf) &&
      /release-notes\/\$\{\{ github\.ref_name \}\}\.md/.test(wf) &&
      /下哪个/.test(notes) &&
      /SHA256SUMS\.txt/.test(notes) &&
      /风险自担/.test(notes),
  );
}

// ── 报告 ──

console.log("=== 卫戍 HUD（独立仓）验证 ===");
for (const line of notes) console.log("  " + line);
if (problems.length) {
  console.log();
  for (const p of problems) console.log(`  [FAIL] ${p}`);
  console.log(`\n[FAIL] ${problems.length} 项未通过`);
  process.exit(1);
}
console.log(`\n[PASS] ${notes.length} 项断言全部通过`);
