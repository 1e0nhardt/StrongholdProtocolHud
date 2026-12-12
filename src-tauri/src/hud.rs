// 卫戍协议 HUD 的真窗口（口径见 `docs/adr/0037` §10 / `docs/adr/0091`）。
//
// 为什么单独一个文件：HUD 的窗口行为（内容尺寸、位置记忆、全局热键）和覆盖层
// （`overlay.rs`）一件都不共用，混在几百行的 `lib.rs` 里没人找得到。
//
// 2026-12-05（ADR-0091）：七块组件各开一个浮窗那套（ADR-0039）整套下线，只剩**两个**窗口：
//
//   · `hud`      = **实况窗**：游戏状态 / 盟约 / 悬赏。宽固定 320、高度跟内容、整窗透明。
//   · `hud-info` = **信息窗**：敌人图鉴 / 棋子图鉴 / 对局记录 / 内存转储。普通置顶窗，用户自由缩放。
//
// 三条硬要求：
//   1. **透明 + 置顶 + 无边框 + 不进任务栏**（建窗参数在 `tauri.conf.json` 里定死）：
//      它是贴在游戏画面上的记录板，不是应用主界面。
//   2. **实况窗高度跟着内容长、宽固定 320**：高度在不同状态下差很多（展开一类特训敌人多一整块、
//      详情卡打开更高），由前端量出来交给 `resize_hud`，别让用户自己拉窗口。信息窗反过来 ——
//      用户拖多大就是多大（`config.hud_info_size`），内容在窗口里滚动（ADR-0091 §5）。
//   3. **打开和点击都不抢焦点**：只 `show()`，从不 `set_focus()` —— 焦点一跳，游戏就切出去了。
//      光有「打开时不聚焦」（`focus: false`）不够：用户点一下 HUD 上的按钮，窗口照样被激活，
//      游戏一失焦就静音。所以实况窗还钉了 `focusable: false`（Windows 上是 `WS_EX_NOACTIVATE`，
//      见 `tauri.conf.json`）。信息窗是**可交互**的那一面（`focusable: true`），它才配吃键盘 / 滚动。
//
// 2026-12-06（ADR-0094）：**鼠标穿透整套删掉**（用户：「点击穿透也不要了」）。实况窗以前常态
// 点透到游戏、靠 `Ctrl+Alt+L` 与信息窗那枚开关解锁；现在它一直收鼠标（`focusable: false` 保证
// 不抢焦点），拖动走顶部那条 8px 的 `hud-drag`。`hud-overlay` 那条路线覆盖层仍是穿透的，与这里无关。
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use tauri::{Emitter, Manager, PhysicalPosition};

use crate::config::{PetPos, PetSize};
use crate::{log_line, win_of, AppState};

/// **实况窗**的 label：`tauri.conf.json` 里必须有同名一项，`src/main.ts` 的 `rootLoaders` 也要有它
/// （否则窗口建出来是个白页）。
pub const HUD_LABEL: &str = "hud";

/// **信息窗**的 label（同上；挂 `HudApp.vue` 的 `info` 分组）
pub const INFO_LABEL: &str = "hud-info";

/// 实况窗的宽度（CSS 像素）的**缺省值**。实际宽度读配置 `liveWidth`（ADR-0143），
/// 只在没配过 / 配坏了时回落到它；`tauri.conf.json` 里 `hud` 那一项与 `src/style.css`
/// 的预览宽度都跟着它，`scripts/verify_hud.mjs` 会把两处对拍。
pub const HUD_WIDTH: f64 = 320.0;

/// 实况窗宽度的可调范围（ADR-0143，设置页滑杆同一口径）。再窄 `本局首领` 那两列四维就挤了，
/// 再宽在 1080p 的游戏画面上会压住太多。
pub const HUD_WIDTH_MIN: f64 = 260.0;
pub const HUD_WIDTH_MAX: f64 = 480.0;

/// 实况窗建窗时的默认高度（前端还没量出内容高度之前用它）。宽度是常量，高度是算出来的。
pub const HUD_HEIGHT_DEFAULT: f64 = 556.0;

/// 实况窗的**内容最小高度**：再少也不缩到这条线以下 —— 防止「加载中…」只有一行字时窗口变成细条。
///
/// 2026-12-09（ADR-0143）从 220 收到 120：卡片可以逐张关掉，只留一张时内容本来就只有一百来像素，
/// 还按 220 撑高会在窗口底部留下一块**透明的死区**（实况窗不穿透，那块会挡住游戏点击）。
pub const HUD_HEIGHT_MIN: f64 = 120.0;

/// 信息窗的默认尺寸（逻辑像素）。用户拖过之后以 `config.hud_info_size` 为准（ADR-0091 §5）。
pub const INFO_WIDTH_DEFAULT: f64 = 560.0;
pub const INFO_HEIGHT_DEFAULT: f64 = 820.0;

/// 信息窗的最小尺寸：再小就放不下「等阶筛选行 + 一列头像」了。
pub const INFO_WIDTH_MIN: f64 = 320.0;
pub const INFO_HEIGHT_MIN: f64 = 240.0;

/// 首次打开时离屏幕右缘 / 上缘的留白（逻辑像素）；之后完全由用户拖到哪记到哪。
const HUD_MARGIN: f64 = 24.0;

/// 两个窗口并排时的间隙（逻辑像素）。
const WINDOW_GAP: f64 = 12.0;

/// 拖拽 / 缩放结束多久之后落盘（毫秒）。拖动过程中事件每几毫秒来一次，一次拖拽只该写一次配置。
const POS_SAVE_DEBOUNCE_MS: u64 = 400;

/// 实况窗的**用户意图**：信息窗应用栏那枚 `hud` 按钮 / 托盘菜单勾选控制它（ADR-0099）。
///
/// 实际可见 = 意图 && 游戏开着 && 前台是游戏或本 HUD —— 用户 2026-12-06：「实况窗如果游戏不在前台
/// 自动隐藏，如果游戏在前台则以信息窗的按钮优先」。所以「自动」只做过滤，永远不覆盖用户的选择。
static LIVE_WANTED: AtomicBool = AtomicBool::new(true);

/// 游戏进程还开着吗（`Arknights.exe` 在不在）。`start_foreground_watch` 每 400 ms 轮一次。
static GAME_RUNNING: AtomicBool = AtomicBool::new(false);
/// 前台是游戏本体吗
static GAME_FOREGROUND: AtomicBool = AtomicBool::new(false);
/// 前台是**本 app 自己的窗口**吗：点信息窗不算「离开游戏」（用户实机报过这条）
static SELF_FOREGROUND: AtomicBool = AtomicBool::new(false);
/// 这个「本 HUD 在前台」是不是**从游戏点过来的**。
///
/// 「点信息窗不算离开游戏」只对**从游戏里点过来**成立：游戏本来就在后台时点信息窗，
/// 看板不该被叫出来（用户 2026-12-06：「游戏切到后台，点击信息窗，也会出现实况窗」）。
/// 判据是前台的一次翻转：`Game → SelfApp` 置真，前台一旦变成别人（或游戏退出）就清掉。
static SELF_FROM_GAME: AtomicBool = AtomicBool::new(false);

/// 托盘图标建起来了吗（建不起来 = 「最小化到托盘」会变成「藏起来就找不回来」）。自检要显示这个。
static TRAY_OK: AtomicBool = AtomicBool::new(false);


/// 前台轮询的间隔（毫秒）：切窗口到这个粒度就够了，再密只是白烧 CPU。
const FOREGROUND_POLL_MS: u64 = 400;

/// 「该藏了」要连续成立多久才真藏（毫秒）。
///
/// 托盘菜单、任务切换器、UAC 提示都会让前台闪一下（菜单属于 explorer）；只看一拍就藏，
/// 会出现「点一下托盘菜单，看板先消失、关掉菜单再冒出来」。显示是先给的，只有藏要等。
const HIDE_AFTER_MS: u64 = 700;

/// 实况窗上一次前端量到的内容高度（`f64` 的位模式）。
///
/// 为什么记着它：再打开 HUD 时直接用上次的高度，不会先按默认高度画一帧再跳（用户看到的是窗口
/// 从 556 蹦到 500 那种抽动）。0 = 还没量过 → 用 `HUD_HEIGHT_DEFAULT`。
static LAST_CONTENT_H: AtomicU64 = AtomicU64::new(0);

/// 信息窗当前的尺寸（逻辑像素，两个 `f64` 的位模式）。`0` = 还没写过 → 用默认尺寸。
static INFO_W: AtomicU64 = AtomicU64::new(0);
static INFO_H: AtomicU64 = AtomicU64::new(0);

/// 位置落盘线程的发送端（`setup` 里建一次）。`0` = 实况窗，`1` = 信息窗。
static POS_TX: [OnceLock<Sender<(i32, i32)>>; 2] = [OnceLock::new(), OnceLock::new()];

/// 信息窗尺寸落盘线程的发送端（逻辑像素）。
static INFO_SIZE_TX: OnceLock<Sender<(f64, f64)>> = OnceLock::new();

/// 拖动 / 缩放要落到配置的哪个字段
#[derive(Clone, Copy, PartialEq, Eq)]
enum PosTarget {
    /// 实况窗：`config.hud_pos`（物理像素）
    Live,
    /// 信息窗：`config.hud_info_pos`（物理像素）
    Info,
}

impl PosTarget {
    fn index(self) -> usize {
        match self {
            PosTarget::Live => 0,
            PosTarget::Info => 1,
        }
    }
}

/// HUD 两个窗口的状态（给前端画窗口头 / 自检面板用，ADR-0099）。
#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct HudState {
    /// 实况窗此刻**真的**可见（= 意图 && 游戏在前台）
    visible: bool,
    /// 信息窗可见吗
    info_visible: bool,
    /// 实况窗的「用户意图」—— 应用栏那枚 `hud` 按钮 / 托盘勾选画的是这个
    live_wanted: bool,
    /// 游戏进程还开着吗（关掉游戏之后看板不该留在桌面上）
    game_running: bool,
    /// 前台是游戏本体吗
    game_foreground: bool,
    /// 前台是本 app 自己的窗口吗（点信息窗不算离开游戏）
    self_foreground: bool,
    /// 本 HUD 这个前台是不是从游戏点过来的（游戏在后台时点信息窗不算）
    self_from_game: bool,
    /// `Ctrl+Alt+H`（信息窗 显示 / 隐藏）注册上了吗
    hotkey_toggle: bool,
    /// 托盘图标建起来了吗
    tray_ok: bool,
}

/// 一次算好的摆放方案：逻辑尺寸 + 物理位置。
struct HudPlan {
    w: f64,
    h: f64,
    x: i32,
    y: i32,
}

/// 拿配置时**不 panic**。
///
/// 为什么：窗口的 webview 在 `Builder::build()` 里就建好、页面立刻开跑，而 `AppState` 是
/// `setup()` 里才 `manage` 的。页面比 `setup()` 更早发 IPC 时，`app.state::<T>()` 会**直接 panic**
/// （`state() called before manage()`），而这条路径在 Windows 上不可 unwind → 整个进程 abort
/// （2026-11-22 上到七个 webview 后实测：一次 `hud_layout_snapshot` 就把应用打没了）。
/// 命令里改用 `State<T>` 参数会得到一条正常错误；函数内部则走这里 —— 拿不到就当作「还没就绪」。
fn with_cfg<R>(app: &tauri::AppHandle, f: impl FnOnce(&mut crate::config::Config, &std::path::Path) -> R) -> Option<R> {
    let state = app.try_state::<AppState>()?;
    let path = state.config_path.clone();
    let mut cfg = state.config.lock().unwrap();
    Some(f(&mut cfg, &path))
}

fn last_content_h() -> f64 {
    f64::from_bits(LAST_CONTENT_H.load(Ordering::SeqCst))
}

/// 配置里记住的实况窗位置（物理像素）
fn saved_pos(app: &tauri::AppHandle) -> Option<PetPos> {
    with_cfg(app, |cfg, _| cfg.hud_pos.clone()).flatten()
}

/// 配置里记住的信息窗位置（物理像素）
fn saved_info_pos(app: &tauri::AppHandle) -> Option<PetPos> {
    with_cfg(app, |cfg, _| cfg.hud_info_pos.clone()).flatten()
}

/// 配置里记住的信息窗尺寸（逻辑像素）
fn saved_info_size(app: &tauri::AppHandle) -> Option<PetSize> {
    with_cfg(app, |cfg, _| cfg.hud_info_size).flatten()
}

/// 实况窗的宽度（ADR-0143）：配置 `liveWidth` → 夹进 `HUD_WIDTH_MIN..HUD_WIDTH_MAX`，
/// 没配过 / 配坏了回落到 `HUD_WIDTH`。
///
/// 宽度是**窗口尺寸**而不是 CSS：实况窗里的卡片一律铺满窗口，所以「卡片宽度」就是它。
fn live_width(app: &tauri::AppHandle) -> f64 {
    let want = with_cfg(app, |cfg, _| cfg.live_width.as_f64()).flatten();
    match want {
        Some(w) if w.is_finite() => w.clamp(HUD_WIDTH_MIN, HUD_WIDTH_MAX),
        _ => HUD_WIDTH,
    }
}

/// 宽度变了之后按「上一拍内容高度」重摆一次实况窗（ADR-0143）。
///
/// 只动宽度：`plan_hud` 会顺带把位置夹回显示器内（右缘加宽可能顶出屏幕）。
/// 拿不到内容高度时用 `HUD_HEIGHT_DEFAULT`；下一拍前端量完会再纠一次。
pub fn apply_live_width(app: &tauri::AppHandle) {
    let h = last_content_h();
    let h = if h.is_finite() && h > 0.0 { h } else { HUD_HEIGHT_DEFAULT };
    if let Ok(plan) = plan_hud(app, h, saved_pos(app)) {
        let _ = apply_hud(app, HUD_LABEL, &plan);
    }
}

/// 当前信息窗尺寸：内存里那份 → 配置那份 → 默认。
fn info_size(app: &tauri::AppHandle) -> (f64, f64) {
    let w = f64::from_bits(INFO_W.load(Ordering::SeqCst));
    let h = f64::from_bits(INFO_H.load(Ordering::SeqCst));
    if w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0 {
        return (w, h);
    }
    match saved_info_size(app) {
        Some(s) if s.width.is_finite() && s.height.is_finite() && s.width > 0.0 && s.height > 0.0 => {
            (s.width, s.height)
        }
        _ => (INFO_WIDTH_DEFAULT, INFO_HEIGHT_DEFAULT),
    }
}

/// 把配置里那份尺寸灌进内存（`setup` 里一次；之后以窗口事件为准）。
fn load_info_size(app: &tauri::AppHandle) -> (f64, f64) {
    let (w, h) = info_size(app);
    INFO_W.store(w.to_bits(), Ordering::SeqCst);
    INFO_H.store(h.to_bits(), Ordering::SeqCst);
    (w, h)
}

/// 信息窗尺寸夹取（纯函数，单测直接跑）：不低于最小值、不超出显示器可视区。
fn clamp_info_size(w: f64, h: f64, mon_w: f64, mon_h: f64) -> (f64, f64) {
    let max_w = (mon_w - 2.0 * HUD_MARGIN).max(INFO_WIDTH_MIN);
    let max_h = (mon_h - 2.0 * HUD_MARGIN).max(INFO_HEIGHT_MIN);
    let want_w = if w.is_finite() && w > 0.0 { w } else { INFO_WIDTH_DEFAULT };
    let want_h = if h.is_finite() && h > 0.0 { h } else { INFO_HEIGHT_DEFAULT };
    (want_w.clamp(INFO_WIDTH_MIN, max_w), want_h.clamp(INFO_HEIGHT_MIN, max_h))
}

/// 信息窗第一次出现时落在哪（纯函数，单测直接跑）：**优先贴在实况窗左边**（右边放不下就贴右边），
/// 都不行落显示器左上角。两窗不叠是这里的唯一目的。
#[allow(clippy::too_many_arguments)]
fn info_default_pos(
    live: Option<(i32, i32)>,
    live_w_px: i32,
    info_w_px: i32,
    gap_px: i32,
    margin_px: i32,
    mon: (i32, i32, i32, i32),
) -> (i32, i32) {
    let (left, top, mon_w, _mon_h) = mon;
    match live {
        // 实况窗左边放得下：贴它左边（默认位置就是这里）
        Some((lx, ly)) if lx - gap_px - info_w_px >= left => (lx - gap_px - info_w_px, ly),
        // 左边放不下，右边放得下：贴它右边
        Some((lx, ly)) if lx + live_w_px + gap_px + info_w_px <= left + mon_w => {
            (lx + live_w_px + gap_px, ly)
        }
        // 两边都放不下：落左上角留白处（用户可以再拖）
        _ => (left + margin_px, top + margin_px),
    }
}

/// HUD 该落在哪块显示器：优先实况窗自己当前那块，其次主显示器。
fn monitor_rect(app: &tauri::AppHandle) -> Option<(i32, i32, i32, i32)> {
    let m = win_of(app, HUD_LABEL)
        .and_then(|h| h.current_monitor().ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten())?;
    Some((
        m.position().x,
        m.position().y,
        m.size().width as i32,
        m.size().height as i32,
    ))
}

/// 算一次实况窗的摆放方案：宽 = 配置 `liveWidth`（ADR-0143，缺省 `HUD_WIDTH`，显示器特别窄时夹一下），
/// 高 = 前端量的内容高度，位置 = 记住的（夹进显示器）。
fn plan_hud(
    app: &tauri::AppHandle,
    content_h: f64,
    saved: Option<PetPos>,
) -> Result<HudPlan, String> {
    let hud = win_of(app, HUD_LABEL).ok_or("实况窗不存在")?;
    let scale = hud.scale_factor().unwrap_or(1.0);
    let (left, top, mon_w, mon_h) = monitor_rect(app).unwrap_or((0, 0, 1920, 1080));

    // 高度：前端量的（逻辑像素）→ 夹到「不低于一行字、不超过显示器（留上下留白）」
    let want = if content_h.is_finite() && content_h > 0.0 {
        content_h
    } else {
        HUD_HEIGHT_DEFAULT
    };
    let max_h = ((mon_h as f64) / scale - 2.0 * HUD_MARGIN).max(HUD_HEIGHT_MIN);
    let h = want.clamp(HUD_HEIGHT_MIN, max_h);
    // 宽度：用户配的那一档（ADR-0143）；显示器特别窄时还是夹一下，宁可窄一点也不能横出屏幕
    let want_w = live_width(app);
    let max_w = ((mon_w as f64) / scale - 2.0 * HUD_MARGIN).max(HUD_WIDTH_MIN);
    let w = want_w.min(max_w);

    // 位置：记住的优先；第一次打开落在**右上角**（游戏里的可操作区一般不在那儿）
    let w_px = (w * scale).round() as i32;
    let h_px = (h * scale).round() as i32;
    let margin = (HUD_MARGIN * scale).round() as i32;
    let (x0, y0) = match saved {
        Some(p) => (p.x, p.y),
        None => (left + mon_w - w_px - margin, top + margin),
    };
    // 整窗留在显示器内：换分辨率 / 拔副屏之后，记住的坐标可能已经落到屏幕外
    let x = x0.clamp(left, (left + mon_w - w_px).max(left));
    let y = y0.clamp(top, (top + mon_h - h_px).max(top));
    Ok(HudPlan { w, h, x, y })
}

/// 算一次信息窗的摆放方案：尺寸 = 用户拖出来的（夹进显示器），位置 = 记住的 / 贴实况窗左边。
///
/// `live` 是**这一次**实况窗要落在哪（物理像素），由 `plan_hud` 算出来直接传进来 ——
/// 不要在这里读 `hud.outer_position()`：`set_position` 在 Windows 上是**异步**的，同一个
/// `show_hud` 里刚摆完就读，读到的还是窗口隐藏时的旧坐标，于是「贴左边」会贴到屏幕上某个
/// 跟实况窗无关的位置去（2026-12-05 实测：信息窗被摆到 (1931,12)，跑到屏幕外）。
fn plan_info(app: &tauri::AppHandle, live: Option<(i32, i32)>) -> Result<HudPlan, String> {
    let win = win_of(app, INFO_LABEL).ok_or("信息窗不存在")?;
    let scale = win.scale_factor().unwrap_or(1.0);
    let (left, top, mon_w, mon_h) = monitor_rect(app).unwrap_or((0, 0, 1920, 1080));
    let (want_w, want_h) = info_size(app);
    let (w, h) = clamp_info_size(want_w, want_h, mon_w as f64 / scale, mon_h as f64 / scale);

    let w_px = (w * scale).round() as i32;
    let h_px = (h * scale).round() as i32;
    let margin = (HUD_MARGIN * scale).round() as i32;
    let gap = (WINDOW_GAP * scale).round() as i32;
    let live_w_px = (live_width(app) * scale).round() as i32;
    let (x0, y0) = match saved_info_pos(app) {
        Some(p) => (p.x, p.y),
        None => info_default_pos(live, live_w_px, w_px, gap, margin, (left, top, mon_w, mon_h)),
    };
    let x = x0.clamp(left, (left + mon_w - w_px).max(left));
    let y = y0.clamp(top, (top + mon_h - h_px).max(top));
    Ok(HudPlan { w, h, x, y })
}

/// 把方案落到窗口上。尺寸和位置都没变就一个窗口调用都不发（`set_size` 会让 webview 重排，
/// 白闪一下；前端每次 ResizeObserver 回调都可能算出同样的高度）。
fn apply_hud(app: &tauri::AppHandle, label: &str, plan: &HudPlan) -> Result<(), String> {
    let win = win_of(app, label).ok_or_else(|| format!("{label} 窗口不存在"))?;
    let scale = win.scale_factor().unwrap_or(1.0);
    let want_w = (plan.w * scale).round() as u32;
    let want_h = (plan.h * scale).round() as u32;
    if let Ok(cur) = win.inner_size() {
        if cur.width != want_w || cur.height != want_h {
            win.set_size(tauri::LogicalSize::new(plan.w, plan.h))
                .map_err(|e| e.to_string())?;
        }
    }
    if let Ok(pos) = win.outer_position() {
        if pos.x != plan.x || pos.y != plan.y {
            win.set_position(PhysicalPosition::new(plan.x, plan.y))
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// 建窗后的一次性接线：隐藏、把关闭请求变成「收起」、起位置 / 尺寸落盘线程。
///
/// 顺序有讲究（同 `lib.rs` 起窗口那一段）：`tauri.conf.json` 里两个窗口都是 `visible: false` 建的，
/// 显示时机由 `open_hud` 决定（先摆好尺寸位置再 `show()`），否则会先在 Windows 的级联位置
/// 露一下再跳过去。
pub fn setup(app: &tauri::AppHandle) {
    let Some(hud) = win_of(app, HUD_LABEL) else {
        log_line(app, "HUD：实况窗没建出来（tauri.conf.json 里少了 hud 这一项？）");
        return;
    };
    let _ = hud.hide();
    // 建窗参数里已经写了，这里再兜一遍：HUD 不该出现在任务栏里
    let _ = hud.set_skip_taskbar(true);
    let handle = app.clone();
    hud.on_window_event(move |event| {
        // Alt+F4 / 系统菜单关闭 = 收起实况窗（**只收自己**，ADR-0099）
        if let tauri::WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
            set_live_wanted(&handle, false);
        }
    });
    start_pos_saver(app.clone(), PosTarget::Live);
    // 信息窗的两条落盘线程**先起**：下面 `apply_hud` 会触发 `Moved` / `Resized`，
    // 线程没起的话那两条事件只会在日志里刷「落盘线程没起」。
    start_pos_saver(app.clone(), PosTarget::Info);
    start_info_size_saver(app.clone());

    match win_of(app, INFO_LABEL) {
        Some(info) => {
            let _ = info.hide();
            let _ = info.set_skip_taskbar(true);
            // 普通可缩放窗口（ADR-0091 §5）：conf 里已经写了，这里再兜一遍
            let _ = info.set_resizable(true);
            load_info_size(app);
            // 冷启动第一帧就按记住的尺寸 / 位置摆，不让用户看见它先蹦一下。
            // 「贴实况窗左边」按**实况窗将要落的那里**算（同一个 plan_hud），不读窗口坐标。
            let live_at = plan_hud(app, last_content_h(), saved_pos(app))
                .ok()
                .map(|p| (p.x, p.y));
            if let Ok(plan) = plan_info(app, live_at) {
                let _ = apply_hud(app, INFO_LABEL, &plan);
            }
            let handle = app.clone();
            info.on_window_event(move |event| {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    // 只收信息窗自己（ADR-0099）：回来的路是托盘左键或 Ctrl+Alt+H
                    hide_info(&handle);
                    emit_state(&handle);
                }
            });
        }
        None => log_line(app, "HUD：信息窗没建出来（tauri.conf.json 里少了 hud-info 这一项？）"),
    }

    if let Ok(cfg) = serde_json::to_string(&saved_pos(app)) {
        log_line(app, &format!("HUD 窗口已建好并隐藏（实况窗记住的位置={cfg}）"));
    }
}

// ---- 两个窗口各自的显示 / 隐藏（ADR-0099）----
//
// 用户 2026-12-06：「信息窗和实况窗我都不想常驻，并且希望可以各自隐藏、显示」。
// 于是「可见」从「一次动作」变成**每个窗口自己的一份状态**：
//
//   · 信息窗：`Ctrl+Alt+H`（热键）/ 托盘左键 / 应用栏「最小化」—— 想藏就藏，想叫就叫得回来。
//   · 实况窗：`LIVE_WANTED`（用户意图）&& `GAME_FOREGROUND`（游戏在前台）。
//     「自动隐藏」只做过滤，永远不覆盖用户的选择（用户：「以信息窗的按钮优先」）。
//
// 每次变化都广播一条 `hud-state`：应用栏那两枚按钮、自检面板、托盘菜单勾选都跟着它走。

fn info_visible_now(app: &tauri::AppHandle) -> bool {
    win_of(app, INFO_LABEL)
        .and_then(|w| w.is_visible().ok())
        .unwrap_or(false)
}

fn live_visible_now(app: &tauri::AppHandle) -> bool {
    win_of(app, HUD_LABEL)
        .and_then(|w| w.is_visible().ok())
        .unwrap_or(false)
}

/// 显示信息窗：按记住的位置 / 尺寸摆好再 `show()`（**不抢焦点**：只 show，从不 set_focus）。
fn show_info(app: &tauri::AppHandle) -> Result<(), String> {
    // 「贴实况窗左边」按**实况窗将要落的那里**算（实况窗这会儿可能正因为游戏不在前台而藏着）
    let live_at = plan_hud(app, last_content_h(), saved_pos(app))
        .ok()
        .map(|p| (p.x, p.y));
    let plan = plan_info(app, live_at)?;
    apply_hud(app, INFO_LABEL, &plan)?;
    if let Some(info) = win_of(app, INFO_LABEL) {
        let _ = app.emit_to(INFO_LABEL, "hud-opened", ());
        info.show().map_err(|e| e.to_string())?;
    }
    log_line(
        app,
        &format!("信息窗显示：({},{}) {}×{}", plan.x, plan.y, plan.w, plan.h),
    );

    // **平时不**在这里开出怪识别（ADR-0052，用户 2026-11-24：「点击之前不主动扫盘」）：
    // 读一次游戏堆是 2~7 s / 几 GB，HUD 一打开就干这件事，等于按一下热键就先卡一阵。
    //
    // 2026-11-27（ADR-0060）：正常运行时的开关是 `netsniff::spawn_auto`（抓到本局 `300` → 开；
    // 对局结束 → 停）。**但那条链的前提是抓包起得来**（要管理员 + raw socket + 防火墙放行）。
    // 抓包要是起不来，判断链整条断掉 —— 这时退回「打开 HUD 就开扫」，至少别让这一局完全没数据。
    // 抓包正常时不走这条：一局 40 分钟里用户可能反复开关 HUD，每次开都重扫 5 GB 不行。
    if !crate::netsniff::stats().last_error.is_empty() && !crate::memrounds::snapshot_now().running {
        crate::memrounds::start(app.clone(), false);
        log_line(app, "网络旁路不可用 → 退回「打开 HUD 就开内存扫描」（ADR-0060 退化路径）");
    }
    Ok(())
}

/// 收起信息窗（热键 / 托盘左键 / 应用栏「最小化」）。webview 保活，下次打开还在这一页。
fn hide_info(app: &tauri::AppHandle) {
    if let Some(info) = win_of(app, INFO_LABEL) {
        let _ = info.hide();
    }
    // **不**在这里停出怪识别（ADR-0052）：藏窗口不等于断局，停了就等于「一局记录断成几截」。
    log_line(app, "信息窗隐藏（托盘左键 / Ctrl+Alt+H 叫回来）");
}

/// 显示实况窗：按记住的位置与上次量到的高度摆好再 show。
fn show_live(app: &tauri::AppHandle) -> Result<(), String> {
    let plan = plan_hud(app, last_content_h(), saved_pos(app))?;
    apply_hud(app, HUD_LABEL, &plan)?;
    let hud = win_of(app, HUD_LABEL).ok_or("实况窗不存在")?;
    let _ = app.emit_to(HUD_LABEL, "hud-opened", ());
    hud.show().map_err(|e| e.to_string())?;
    log_line(
        app,
        &format!("实况窗显示：({},{}) {}×{}", plan.x, plan.y, plan.w, plan.h),
    );
    Ok(())
}

fn hide_live(app: &tauri::AppHandle) {
    if let Some(hud) = win_of(app, HUD_LABEL) {
        let _ = hud.hide();
    }
    // 路线覆盖层跟着实况窗走（ADR-0071）：实况窗藏了却还留几条线在游戏画面上，只会让人以为画错了
    crate::overlay::hide_now(app);
    log_line(app, "实况窗隐藏");
}

/// 按「意图 && 该不该显示」把实况窗摆成该有的样子。**状态没变就一个窗口调用都不发**
/// （`show()` / `hide()` 会打断合成器，前台每 400 ms 轮一次更不该反复 show）。
pub fn apply_live(app: &tauri::AppHandle) {
    let want = live_wanted() && live_allowed();
    if want == live_visible_now(app) {
        return;
    }
    if want {
        if let Err(e) = show_live(app) {
            log_line(app, &format!("实况窗显示失败：{e}"));
        }
    } else {
        hide_live(app);
    }
    emit_state(app);
}

/// 这一刻实况窗「该不该显示」的自动条件：游戏开着，且前台是游戏**或从游戏点过来的本 HUD**。
///
/// 后半句是实机修正的：在游戏里点一下信息窗，前台就变成我们自己 —— 那不是「离开游戏」，
/// 看板不该跟着藏（用户 2026-12-06 报的第一条）。但反过来也成立：游戏本来就在后台时点信息窗，
/// **不能**把看板叫出来（同一天报的第二条），所以「本 HUD」只在 `Game → SelfApp` 这条翻转上算数。
fn live_allowed() -> bool {
    if !game_running() {
        return false;
    }
    game_foreground() || (self_foreground() && self_from_game())
}

/// 这个「本 HUD 在前台」是不是从游戏点过来的
pub fn self_from_game() -> bool {
    SELF_FROM_GAME.load(Ordering::SeqCst)
}

/// 把当前状态广播出去 + 同步托盘菜单勾选。任何可见性或意图变化都要走它。
pub fn emit_state(app: &tauri::AppHandle) {
    let _ = app.emit("hud-state", hud_state_of(app));
    crate::tray::sync_menu(app);
}

pub fn hud_state_of(app: &tauri::AppHandle) -> HudState {
    HudState {
        visible: live_visible_now(app),
        info_visible: info_visible_now(app),
        live_wanted: live_wanted(),
        game_running: game_running(),
        game_foreground: game_foreground(),
        self_foreground: self_foreground(),
        self_from_game: self_from_game(),
        hotkey_toggle: hotkey_ok(),
        tray_ok: TRAY_OK.load(Ordering::SeqCst),
    }
}

/// 信息窗此刻可见吗（托盘菜单勾选 / 自检用）
pub fn info_visible(app: &tauri::AppHandle) -> bool {
    info_visible_now(app)
}

/// 实况窗的「用户意图」（应用栏那枚 `hud` 按钮 / 托盘勾选画的是它）
pub fn live_wanted() -> bool {
    LIVE_WANTED.load(Ordering::SeqCst)
}

/// 游戏现在是不是前台（`Arknights.exe` 占着前台窗口）
pub fn game_foreground() -> bool {
    GAME_FOREGROUND.load(Ordering::SeqCst)
}

pub fn tray_ok() -> bool {
    TRAY_OK.load(Ordering::SeqCst)
}

/// 托盘图标建成功了吗（建失败时「最小化到托盘」会变成「藏起来就找不回来」，自检要报）
pub fn note_tray_ok(ok: bool) {
    TRAY_OK.store(ok, Ordering::SeqCst);
}

/// 改「实况窗意图」（应用栏 `hud` 按钮 / 托盘勾选 / 命令共用）。
///
/// 意图是**用户的选择**，自动隐藏动不了它：意图为开、游戏不在前台时窗口仍然藏着，
/// 等游戏回到前台自己出来。
pub fn set_live_wanted(app: &tauri::AppHandle, wanted: bool) {
    LIVE_WANTED.store(wanted, Ordering::SeqCst);
    log_line(app, &format!("实况窗意图 = {}", if wanted { "显示" } else { "隐藏" }));
    apply_live(app);
}

/// 信息窗显示 / 隐藏（`Ctrl+Alt+H` 与托盘左键共用）。
pub fn toggle_info(app: &tauri::AppHandle) {
    if info_visible_now(app) {
        hide_info(app);
    } else if let Err(e) = show_info(app) {
        log_line(app, &format!("信息窗显示失败：{e}"));
    }
    emit_state(app);
}

/// 游戏进程还开着吗（`hud.rs` 自己的入口，给命令 / 自检用）
pub fn game_running() -> bool {
    GAME_RUNNING.load(Ordering::SeqCst)
}

/// 前台是本 app 自己的窗口吗（点信息窗不算离开游戏）
pub fn self_foreground() -> bool {
    SELF_FOREGROUND.load(Ordering::SeqCst)
}

/// 这一刻的前台快照（一次轮询判完两件事，免得三处各查一遍进程表）
#[derive(Clone, Copy, PartialEq, Eq)]
struct FgSnapshot {
    running: bool,
    kind: crate::win::ForegroundKind,
}

impl FgSnapshot {
    fn game(&self) -> bool {
        self.kind == crate::win::ForegroundKind::Game
    }
    fn self_app(&self) -> bool {
        self.kind == crate::win::ForegroundKind::SelfApp
    }
    /// 该不该显示看板的自动条件（`live_allowed` 的快照版，供轮询用）
    fn allows(&self, from_game: bool) -> bool {
        self.running && (self.game() || (self.self_app() && from_game))
    }
}

fn fg_snapshot() -> FgSnapshot {
    FgSnapshot {
        running: crate::win::game_running(),
        kind: crate::win::foreground_kind(),
    }
}

fn store_fg(f: FgSnapshot) {
    GAME_RUNNING.store(f.running, Ordering::SeqCst);
    GAME_FOREGROUND.store(f.game(), Ordering::SeqCst);
    SELF_FOREGROUND.store(f.self_app(), Ordering::SeqCst);
}

/// 前台翻转时维护 `SELF_FROM_GAME`：只有 `Game → SelfApp` 这一跳算「从游戏点过来」，
/// 一旦去了别处（或游戏退出）就作废。
fn note_latch(prev: FgSnapshot, now: FgSnapshot) {
    if now.self_app() && prev.game() {
        SELF_FROM_GAME.store(true, Ordering::SeqCst);
    } else if !now.self_app() || !now.running {
        SELF_FROM_GAME.store(false, Ordering::SeqCst);
    }
}

fn fg_label(f: FgSnapshot, from_game: bool) -> &'static str {
    if !f.running {
        "游戏没开"
    } else if f.game() {
        "游戏"
    } else if f.self_app() {
        if from_game {
            "本 HUD（从游戏点过来）"
        } else {
            "本 HUD（游戏在后台）"
        }
    } else {
        "别的程序"
    }
}

/// 前台轮询：游戏开着 / 前台是谁 变了就重算实况窗。
///
/// - **显示立刻**：用户一切回游戏（或从游戏点开信息窗）看板马上出现。
/// - **隐藏要等 `HIDE_AFTER_MS`**：托盘菜单、任务切换器、UAC 提示会让前台闪一下，
///   只看一拍就藏，会出现「点一下托盘菜单，看板先没、关掉菜单又冒出来」。
///
/// 起线程前**先同步判一次**：紧接着的 `open_hud` 就要用它，等 400 ms 会让实况窗晚一拍才出现。
pub fn start_foreground_watch(app: tauri::AppHandle) {
    let first = fg_snapshot();
    store_fg(first);
    log_line(
        &app,
        &format!(
            "前台轮询：起（游戏运行={} 前台={}，每 {FOREGROUND_POLL_MS} ms 一次）",
            first.running,
            fg_label(first, false)
        ),
    );
    std::thread::spawn(move || {
        let mut last = first;
        loop {
            std::thread::sleep(Duration::from_millis(FOREGROUND_POLL_MS));
            let mut f = fg_snapshot();
            if f == last {
                continue;
            }
            // 该藏、而且现在正显示着 → 先等一个去抖窗口再判一次
            if !f.allows(SELF_FROM_GAME.load(Ordering::SeqCst)) && live_visible_now(&app) {
                std::thread::sleep(Duration::from_millis(HIDE_AFTER_MS));
                f = fg_snapshot();
                if f == last {
                    continue;
                }
            }
            note_latch(last, f);
            last = f;
            store_fg(f);
            log_line(
                &app,
                &format!(
                    "前台 = {}（实况窗按意图重算）",
                    fg_label(f, SELF_FROM_GAME.load(Ordering::SeqCst))
                ),
            );
            apply_live(&app);
        }
    });
}

// ---- 手动拖动（ADR-0100）：不走 Win32 的「非客户区移动」----
//
// `data-tauri-drag-region` 走的是 `WM_NCLBUTTONDOWN(HTCAPTION)` 那套原生移动，**前提是窗口能拿到激活**。
// 游戏全屏时前台被它钉住：我们的窗口照样看得见、点得到，但激活会被游戏抢回去 —— 原生移动中途被打断，
// 表现就是「拖不动」（用户 2026-12-06 报的「信息窗口拖不动了」）。而且 `GetAsyncKeyState` 在
// 「前台是别的进程」时也不可靠，所以这里**不读任何键鼠状态**：
//
//   · 起点：前端 `pointerdown` → `hud_drag`（记下光标与窗口位置，起一条循环）
//   · 跟手：循环里只读 `GetCursorPos`，把窗口摆到「窗口起点 + 光标位移」，`SetWindowPos` + `SWP_NOACTIVATE`
//   · 终点：前端 `pointerup`（指针捕获保证拿得到）→ `hud_drag_end`；万一来不及，
//     光标静止 1.5 s 或 60 s 上限也会自己收。

/// 光标位置（物理像素，和 `config.hudPos` 同一套坐标）
#[cfg(target_os = "windows")]
fn cursor_pos() -> (i32, i32) {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
    unsafe {
        let mut p: POINT = std::mem::zeroed();
        let _ = GetCursorPos(&mut p);
        (p.x, p.y)
    }
}

/// 把窗口挪到物理坐标（不带激活、不带尺寸变化；异步派发，别卡住这条线程）
#[cfg(target_os = "windows")]
fn move_window(win: &tauri::WebviewWindow, x: i32, y: i32) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
    };
    if let Ok(hwnd) = win.hwnd() {
        unsafe {
            // `win.hwnd()` 给的是 `windows` crate 的 `HWND` newtype，`windows-sys` 要裸指针
            SetWindowPos(
                hwnd.0,
                std::ptr::null_mut(),
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
            );
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn cursor_pos() -> (i32, i32) {
    (0, 0)
}
#[cfg(not(target_os = "windows"))]
fn move_window(_win: &tauri::WebviewWindow, _x: i32, _y: i32) {}

/// 拖动的「代」：每次开始 +1，老的循环看到自己的代不是当前的就直接退出（也当结束用）。
///
/// 为什么不用一个 bool：`pointerup` 有时会丢（窗口在光标下面被挪动、指针捕获没拿到），
/// 那时得靠「光标静止」兜底收尾；而用户完全可以在这 1.5 s 里再按一次 —— 用代计数，
/// 新的一次直接接管，不会像 bool 那样「第二次按下被吞掉」。
static DRAG_GEN: AtomicU64 = AtomicU64::new(0);

/// 开始一次手动拖动：记下「光标起点」与「窗口起点」，之后每 8 ms 把窗口摆到
/// `窗口起点 + (光标 - 光标起点)`，直到新一代拖动接手（`hud_drag_end` 也算一次换代）。
pub fn begin_drag(app: &tauri::AppHandle, label: &'static str) -> Result<(), String> {
    let win = win_of(app, label).ok_or("窗口不存在")?;
    let gen = DRAG_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let app = app.clone();
    std::thread::spawn(move || {
        let (sx, sy) = cursor_pos();
        let (wx, wy) = win.outer_position().map(|p| (p.x, p.y)).unwrap_or((0, 0));
        let t0 = std::time::Instant::now();
        let mut last_cursor = (sx, sy);
        let mut last_move = std::time::Instant::now();
        loop {
            std::thread::sleep(Duration::from_millis(8));
            if DRAG_GEN.load(Ordering::SeqCst) != gen {
                break;
            }
            if t0.elapsed() > Duration::from_secs(60) {
                break;
            }
            let (cx, cy) = cursor_pos();
            if (cx, cy) == last_cursor {
                // 松手了但没收到 `hud_drag_end`（捕获丢了 / 页面重载）：静止太久就自己收
                if last_move.elapsed() > Duration::from_millis(1500) {
                    break;
                }
                continue;
            }
            last_cursor = (cx, cy);
            last_move = std::time::Instant::now();
            move_window(&win, wx + (cx - sx), wy + (cy - sy));
        }
        log_line(
            &app,
            &format!("拖动 {label}：{} ms 收尾", t0.elapsed().as_millis()),
        );
    });
    Ok(())
}

/// 拖动结束（前端 `pointerup` / `pointercancel` / 丢捕获时调）
pub fn end_drag() {
    DRAG_GEN.fetch_add(1, Ordering::SeqCst);
}

/// 第二次启动时的唤醒（`instance` 的唤醒通道落到这里）：信息窗叫回来，实况窗按「意图 && 前台」重算；
/// 已经在显示的窗口重新置顶（置顶窗口可能被别的全屏程序压下去）。
pub fn wake(app: &tauri::AppHandle) {

    if !info_visible_now(app) {
        if let Err(e) = show_info(app) {
            log_line(app, &format!("唤醒失败：{e}"));
        }
    }
    apply_live(app);
    if live_visible_now(app) {
        if let Some(hud) = win_of(app, HUD_LABEL) {
            let _ = hud.set_always_on_top(true);
        }
    }
    if info_visible_now(app) {
        if let Some(info) = win_of(app, INFO_LABEL) {
            let _ = info.set_always_on_top(true);
        }
    }
    emit_state(app);
    log_line(app, "唤醒：信息窗已叫回来，实况窗按「意图 && 前台」重算");
}

/// 显示 / 隐藏**信息窗**（全局热键 `Ctrl+Alt+H` 走这条，托盘左键同理）
fn toggle_hud(app: &tauri::AppHandle) {
    toggle_info(app);
}

/// 开 / 关**实况窗**的鼠标穿透那套已删（ADR-0094）。这里只留显示 / 隐藏。

// ---- 窗口移动 / 缩放：停手 400ms 后落盘（一次拖拽只写一次配置）----

/// 把一次拖动后的坐标写进配置（`hud_pos` / `hud_info_pos`）。
fn save_window_pos(app: &tauri::AppHandle, target: PosTarget, x: i32, y: i32) {
    let done = with_cfg(app, |cfg, path| {
        let pos = PetPos { x, y };
        if target == PosTarget::Live {
            cfg.hud_pos = Some(pos);
        } else {
            cfg.hud_info_pos = Some(pos);
        }
        cfg.save(path)
    });
    match done {
        Some(Err(e)) => log_line(app, &format!("HUD 位置落盘失败：{e}")),
        None => log_line(app, "HUD 位置落盘：配置状态还没就绪（忽略这一条）"),
        Some(Ok(())) => {}
    }
}

/// 把信息窗当前的尺寸（逻辑像素）写进配置。
fn save_info_size(app: &tauri::AppHandle, w: f64, h: f64) {
    INFO_W.store(w.to_bits(), Ordering::SeqCst);
    INFO_H.store(h.to_bits(), Ordering::SeqCst);
    let done = with_cfg(app, |cfg, path| {
        cfg.hud_info_size = Some(PetSize {
            width: w,
            height: h,
        });
        cfg.save(path)
    });
    match done {
        Some(Err(e)) => log_line(app, &format!("信息窗尺寸落盘失败：{e}")),
        None => log_line(app, "信息窗尺寸落盘：配置状态还没就绪（忽略这一条）"),
        Some(Ok(())) => {}
    }
}

/// 起一个「位置落盘」线程：`Moved` 事件把新坐标丢进来，安静 `POS_SAVE_DEBOUNCE_MS` 之后写配置。
///
/// 为什么不在 `Moved` 里直接写：拖动时它每几毫秒来一次，而 `config.json` 又不小，
/// 一次拖拽能写上百次。也不能像桌宠那样在拖动结束时由前端调命令 ——
/// HUD 的拖动是 `data-tauri-drag-region` 走窗口自身那一套，前端拿不到「拖完了」这一刻。
fn start_pos_saver(app: tauri::AppHandle, target: PosTarget) {
    let (tx, rx) = channel::<(i32, i32)>();
    if POS_TX[target.index()].set(tx).is_err() {
        return; // 已经起过了（dev 热重载不会走到，但别让这里成为 panic 点）
    }
    std::thread::spawn(move || loop {
        // 先等第一次移动，再在「没新事件」的空档里落盘
        let mut last = match rx.recv() {
            Ok(v) => v,
            Err(_) => return, // 发送端没了 = 进程在退
        };
        loop {
            match rx.recv_timeout(Duration::from_millis(POS_SAVE_DEBOUNCE_MS)) {
                Ok(v) => last = v,
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        save_window_pos(&app, target, last.0, last.1);
    });
}

/// 信息窗尺寸的落盘线程（同位置那条，只是载荷是逻辑宽高）。
fn start_info_size_saver(app: tauri::AppHandle) {
    let (tx, rx) = channel::<(f64, f64)>();
    if INFO_SIZE_TX.set(tx).is_err() {
        return;
    }
    std::thread::spawn(move || loop {
        let mut last = match rx.recv() {
            Ok(v) => v,
            Err(_) => return,
        };
        loop {
            match rx.recv_timeout(Duration::from_millis(POS_SAVE_DEBOUNCE_MS)) {
                Ok(v) => last = v,
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        save_info_size(&app, last.0, last.1);
    });
}

fn note_window_moved(app: &tauri::AppHandle, target: PosTarget, x: i32, y: i32) {
    match POS_TX[target.index()].get() {
        Some(tx) => {
            let _ = tx.send((x, y));
        }
        None => log_line(app, "HUD 位置变化：落盘线程没起（忽略这一条）"),
    }
}

/// 实况窗被移动（含我们自己的 `set_position`）：交给落盘线程。
pub fn note_moved(app: &tauri::AppHandle, x: i32, y: i32) {
    note_window_moved(app, PosTarget::Live, x, y);
}

/// 信息窗被移动（同上）。
pub fn note_info_moved(app: &tauri::AppHandle, x: i32, y: i32) {
    note_window_moved(app, PosTarget::Info, x, y);
}

/// 信息窗被缩放：物理像素 → 逻辑像素后交给尺寸落盘线程。
pub fn note_info_resized(app: &tauri::AppHandle, pw: u32, ph: u32) {
    let scale = win_of(app, INFO_LABEL)
        .and_then(|w| w.scale_factor().ok())
        .unwrap_or(1.0);
    if !(scale.is_finite() && scale > 0.0) {
        return;
    }
    let (w, h) = (pw as f64 / scale, ph as f64 / scale);
    if !(w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0) {
        return;
    }
    match INFO_SIZE_TX.get() {
        Some(tx) => {
            let _ = tx.send((w, h));
        }
        None => log_line(app, "信息窗尺寸变化：落盘线程没起（忽略这一条）"),
    }
}

// ---- 全局热键（Win32 `RegisterHotKey` + 该线程自己的消息循环）----
//
// 2026-12-10（ADR-0144）：两条热键**可自定义**（显示 / 隐藏、截图）。配置 `hotkeys` 里各一份
// `{ text, vk, ctrl, alt, shift, win }`；改配置的 `hud_set_hotkeys` 落盘后**投一条线程消息**
// 叫醒这里重新登记 —— `WM_HOTKEY` 只投给注册它的那个线程，所以登记与消息循环必须同线程。
//
// 为什么不用 `tauri-plugin-global-shortcut`：那要加一个 npm 依赖、一份 capability 权限，
// 以及一个从这里下不来的 crate（本机 cargo 缓存里没有）。而这里要的只是「按了键给我一条消息」，
// Win32 的 `RegisterHotKey` 就是这件事本身，失败还能拿到「被占了」这个事实
// （插件的 API 只给一个笼统的错误）。

/// 显示 / 隐藏那条热键的 id（`RegisterHotKey` 的取值范围里随便挑一个）
const HOTKEY_TOGGLE_ID: i32 = 0xA011;
/// 截图那条热键的 id（ADR-0124）
const HOTKEY_SHOT_ID: i32 = 0xA012;
/// 线程消息：按新配置重新登记（`PostThreadMessageW` 投进来）
const WM_HOTKEY_REREGISTER: u32 = 0x8000 + 1;
/// 登记失败时每 2 s 重试的定时器 id
const HOTKEY_RETRY_TIMER: usize = 0x0A13;

static HOTKEY_TOGGLE_OK: AtomicBool = AtomicBool::new(false);
static HOTKEY_SHOT_OK: AtomicBool = AtomicBool::new(false);
/// 热键线程 id（`PostThreadMessageW` 要它；0 = 线程还没起来）
static HOTKEY_TID: AtomicU32 = AtomicU32::new(0);
/// 待登记的那一组（命令写、热键线程取）：`((toggle_mods, toggle_vk), (shot_mods, shot_vk))`
static HOTKEY_PENDING: Mutex<Option<((u32, u32), (u32, u32))>> = Mutex::new(None);

/// 缺省热键：`Ctrl+Alt+H`（显示 / 隐藏 HUD）、`Ctrl+Alt+S`（截图）
#[cfg(target_os = "windows")]
fn default_hotkeys() -> ((u32, u32), (u32, u32)) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, VK_H, VK_S,
    };
    let mods = MOD_CONTROL | MOD_ALT | MOD_NOREPEAT;
    ((mods, VK_H as u32), (mods, VK_S as u32))
}

/// 一份配置 → `(mods, vk)`。至少要一个修饰键（否则全局热键会把普通按键抢走），
/// `vk` 限定在 1..=0xFF（虚拟键码的范围）。
#[cfg(target_os = "windows")]
fn spec_of(v: Option<&serde_json::Value>) -> Option<(u32, u32)> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
    };
    let v = v?;
    let vk = v.get("vk")?.as_u64()? as u32;
    let pick = |k: &str| v.get(k).and_then(|b| b.as_bool()).unwrap_or(false);
    let mut mods = 0u32;
    if pick("ctrl") {
        mods |= MOD_CONTROL;
    }
    if pick("alt") {
        mods |= MOD_ALT;
    }
    if pick("shift") {
        mods |= MOD_SHIFT;
    }
    if pick("win") {
        mods |= MOD_WIN;
    }
    if mods == 0 || vk == 0 || vk > 0xFF {
        return None;
    }
    Some((mods | MOD_NOREPEAT, vk))
}

/// 配置里的两条热键（没配过 / 写坏了就回落 `default_hotkeys`）
#[cfg(target_os = "windows")]
fn hotkey_pair(app: &tauri::AppHandle) -> ((u32, u32), (u32, u32)) {
    let default = default_hotkeys();
    let (t, s) = with_cfg(app, |cfg, _| {
        (
            cfg.hotkeys.get("toggle").cloned(),
            cfg.hotkeys.get("shot").cloned(),
        )
    })
    .unwrap_or((None, None));
    (
        spec_of(t.as_ref()).unwrap_or(default.0),
        spec_of(s.as_ref()).unwrap_or(default.1),
    )
}

/// 两条热键的**显示名**（日志用；配置里带 `text` 就用它）
#[cfg(target_os = "windows")]
fn hotkey_text(app: &tauri::AppHandle) -> (String, String) {
    let pick = |key: &str, fallback: &str| {
        with_cfg(app, |cfg, _| {
            cfg.hotkeys
                .get(key)
                .and_then(|x| x.get("text"))
                .and_then(|x| x.as_str())
                .map(str::to_string)
        })
        .flatten()
        .unwrap_or_else(|| fallback.to_string())
    };
    (pick("toggle", "Ctrl+Alt+H"), pick("shot", "Ctrl+Alt+S"))
}

/// 把这一组热键登记上（先撤旧的）。两条撞同一个组合时第二条必然失败 —— 前端已拦，这里兜底。
#[cfg(target_os = "windows")]
unsafe fn apply_hotkeys(app: &tauri::AppHandle, toggle: (u32, u32), shot: (u32, u32)) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey};
    UnregisterHotKey(std::ptr::null_mut(), HOTKEY_TOGGLE_ID);
    UnregisterHotKey(std::ptr::null_mut(), HOTKEY_SHOT_ID);
    let ok_toggle = RegisterHotKey(std::ptr::null_mut(), HOTKEY_TOGGLE_ID, toggle.0, toggle.1) != 0;
    let ok_shot = shot != toggle
        && RegisterHotKey(std::ptr::null_mut(), HOTKEY_SHOT_ID, shot.0, shot.1) != 0;
    HOTKEY_TOGGLE_OK.store(ok_toggle, Ordering::SeqCst);
    HOTKEY_SHOT_OK.store(ok_shot, Ordering::SeqCst);
    let (t, s) = hotkey_text(app);
    log_line(
        app,
        &format!("HUD 全局热键：{t}（显示/隐藏）注册={ok_toggle} / {s}（截图）注册={ok_shot}（false = 被别的程序占了）"),
    );
    schedule_retry(ok_toggle && ok_shot);
    emit_hotkeys(app);
}

/// 有条没登记上就每 2 s 重试（`WM_TIMER`），两条都好了就把定时器停掉。
#[cfg(target_os = "windows")]
unsafe fn schedule_retry(done: bool) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};
    if done {
        KillTimer(std::ptr::null_mut(), HOTKEY_RETRY_TIMER);
    } else {
        SetTimer(std::ptr::null_mut(), HOTKEY_RETRY_TIMER, 2000, None);
    }
}

/// 重试**没登记上的那一条**（已经登记上的一律不动：同一个 id 重复登记会失败，反而把标记翻错）。
#[cfg(target_os = "windows")]
unsafe fn retry_missing(app: &tauri::AppHandle) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::RegisterHotKey;
    let (toggle, shot) = hotkey_pair(app);
    if !HOTKEY_TOGGLE_OK.load(Ordering::SeqCst) {
        let ok = RegisterHotKey(std::ptr::null_mut(), HOTKEY_TOGGLE_ID, toggle.0, toggle.1) != 0;
        HOTKEY_TOGGLE_OK.store(ok, Ordering::SeqCst);
        if ok {
            let (t, _) = hotkey_text(app);
            log_line(app, &format!("HUD 全局热键：{t}（显示/隐藏）重试成功（占用它的程序已退出）"));
        }
    }
    if !HOTKEY_SHOT_OK.load(Ordering::SeqCst) && shot != toggle {
        let ok = RegisterHotKey(std::ptr::null_mut(), HOTKEY_SHOT_ID, shot.0, shot.1) != 0;
        HOTKEY_SHOT_OK.store(ok, Ordering::SeqCst);
        if ok {
            let (_, s) = hotkey_text(app);
            log_line(app, &format!("HUD 全局热键：{s}（截图）重试成功"));
        }
    }
    let all =
        HOTKEY_TOGGLE_OK.load(Ordering::SeqCst) && HOTKEY_SHOT_OK.load(Ordering::SeqCst);
    if all {
        use windows_sys::Win32::UI::WindowsAndMessaging::KillTimer;
        KillTimer(std::ptr::null_mut(), HOTKEY_RETRY_TIMER);
    }
    emit_hotkeys(app);
}

/// 注册全局热键，然后在这个线程上等消息（`WM_HOTKEY` 只投给注册它的线程）。
#[cfg(target_os = "windows")]
fn spawn_hotkeys(app: tauri::AppHandle) {
    std::thread::spawn(move || unsafe {
        use windows_sys::Win32::System::Threading::GetCurrentThreadId;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetMessageW, PeekMessageW, MSG, PM_NOREMOVE, WM_HOTKEY, WM_TIMER,
        };

        // 先把这条线程的消息队列建出来：`PostThreadMessageW` 要求目标线程已有队列
        let mut msg: MSG = std::mem::zeroed();
        PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_NOREMOVE);
        HOTKEY_TID.store(GetCurrentThreadId(), Ordering::SeqCst);
        let (toggle, shot) = hotkey_pair(&app);
        apply_hotkeys(&app, toggle, shot);
        loop {
            // 0 = WM_QUIT，-1 = 出错；两种都退出（进程结束时这个线程跟着没了，不需要善后）
            if GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) <= 0 {
                break;
            }
            if msg.message == WM_HOTKEY {
                handle_hotkey(&app, &msg);
            } else if msg.message == WM_HOTKEY_REREGISTER {
                if let Some((t, s)) = HOTKEY_PENDING.lock().unwrap().take() {
                    apply_hotkeys(&app, t, s);
                }
            } else if msg.message == WM_TIMER {
                retry_missing(&app);
            }
        }
    });
}

/// `WM_HOTKEY` 到了之后干什么。
#[cfg(target_os = "windows")]
unsafe fn handle_hotkey(app: &tauri::AppHandle, msg: &windows_sys::Win32::UI::WindowsAndMessaging::MSG) {
    if msg.wParam as i32 == HOTKEY_TOGGLE_ID {
        toggle_hud(app);
    } else if msg.wParam as i32 == HOTKEY_SHOT_ID {
        // 截图交给前端：场地 / 相位 / 相机位姿只有它知道，抓图与落盘在 Rust 侧
        let _ = app.emit_to(INFO_LABEL, "shot-request", ());
    }
}

#[cfg(not(target_os = "windows"))]
fn spawn_hotkeys(app: tauri::AppHandle) {
    log_line(&app, "HUD 全局热键：只有 Windows 有（这一版没做别的平台）");
}

/// 把新配置灌给热键线程（非 Windows 上是空操作）。
#[cfg(target_os = "windows")]
pub fn rearm_hotkeys(app: &tauri::AppHandle) {
    let (t, s) = hotkey_pair(app);
    *HOTKEY_PENDING.lock().unwrap() = Some((t, s));
    let tid = HOTKEY_TID.load(Ordering::SeqCst);
    if tid != 0 {
        unsafe {
            use windows_sys::Win32::UI::WindowsAndMessaging::PostThreadMessageW;
            PostThreadMessageW(tid, WM_HOTKEY_REREGISTER, 0, 0);
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn rearm_hotkeys(_app: &tauri::AppHandle) {}

/// 两条热键各自登记上了没有 —— 自检与设置页的「被占用」都看它
pub fn hotkey_flags() -> (bool, bool) {
    (
        HOTKEY_TOGGLE_OK.load(Ordering::SeqCst),
        HOTKEY_SHOT_OK.load(Ordering::SeqCst),
    )
}

/// 显示 / 隐藏那个全局热键当前注册上了没有（`false` = 被别的程序占着）。自检面板要显示这个。
pub fn hotkey_ok() -> bool {
    hotkey_flags().0
}

/// 登记结果广播给两个窗口（设置页据此写「被占用」）
fn emit_hotkeys(app: &tauri::AppHandle) {
    let (toggle, shot) = hotkey_flags();
    let _ = app.emit(
        "hotkey-state",
        serde_json::json!({ "toggle": toggle, "shot": shot }),
    );
}

/// 起热键线程。**必须在窗口都建好之后调**（热键会直接调 `show_hud`）。
pub fn start(app: tauri::AppHandle) {
    spawn_hotkeys(app);
}

// ---- 命令（前端 `src/api.ts` 一一对应）----

/// 打开 HUD（启动时 `setup` 调一次）：信息窗摆出来；实况窗按「意图 && 游戏前台」决定。
#[tauri::command]
pub fn open_hud(app: tauri::AppHandle) -> Result<(), String> {
    show_info(&app)?;
    apply_live(&app);
    emit_state(&app);
    Ok(())
}

/// 前端量到的**实况窗**内容高度（逻辑像素）→ 窗口高度。宽度固定 320，不从这里传。
///
/// 信息窗不走这条：它是用户自由缩放的窗口（ADR-0091 §5），尺寸由 `Resized` 事件落盘。
#[tauri::command]
pub fn resize_hud(app: tauri::AppHandle, height: f64) -> Result<(), String> {
    if height.is_finite() && height > 0.0 {
        LAST_CONTENT_H.store(height.to_bits(), Ordering::SeqCst);
    }
    let plan = plan_hud(&app, height, saved_pos(&app))?;
    apply_hud(&app, HUD_LABEL, &plan)
}

/// 两个窗口的状态（实况窗可见 / 意图 / 信息窗可见 / 游戏前台 / 热键 / 托盘）——前端据此画按钮与自检。
#[tauri::command]
pub fn hud_state(app: tauri::AppHandle) -> HudState {
    hud_state_of(&app)
}

/// 「hud」那枚开关：设实况窗的**用户意图**（应用栏按钮 / 托盘勾选）。返回新状态给前端对齐。
#[tauri::command]
pub fn hud_set_live(app: tauri::AppHandle, visible: bool) -> HudState {
    set_live_wanted(&app, visible);
    hud_state_of(&app)
}

/// 「最小化到托盘」：藏信息窗。回来的路是托盘图标（左键）或 `Ctrl+Alt+H`。
#[tauri::command]
pub fn hud_hide_info(app: tauri::AppHandle) -> HudState {
    hide_info(&app);
    emit_state(&app);
    hud_state_of(&app)
}

/// 拖动窗口（前端 `pointerdown` 时调一次，Rust 侧跟手到 `hud_drag_end`）。见 `begin_drag` 的注释。
#[tauri::command]
pub fn hud_drag(app: tauri::AppHandle, label: String) -> Result<(), String> {
    let target = match label.as_str() {
        "hud" => HUD_LABEL,
        "hud-info" => INFO_LABEL,
        other => return Err(format!("不支持拖动的窗口：{other}")),
    };
    begin_drag(&app, target)
}

/// 拖动结束（前端 `pointerup` / `pointercancel` / 丢指针捕获时调）
#[tauri::command]
pub fn hud_drag_end() {
    end_drag();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 信息窗尺寸夹取：给什么都不许低于最小值、不许超出显示器。
    #[test]
    fn info_size_clamps() {
        assert_eq!(clamp_info_size(420.0, 720.0, 1880.0, 1000.0), (420.0, 720.0));
        assert_eq!(clamp_info_size(10.0, 10.0, 1880.0, 1000.0), (INFO_WIDTH_MIN, INFO_HEIGHT_MIN));
        assert_eq!(clamp_info_size(f64::NAN, 0.0, 1880.0, 1000.0), (INFO_WIDTH_DEFAULT, INFO_HEIGHT_DEFAULT));
        assert_eq!(clamp_info_size(9999.0, 9999.0, 1880.0, 1000.0), (1832.0, 952.0));
    }

    /// 信息窗第一次出现：优先贴实况窗左边，放不下贴右边，都放不下落左上角。
    #[test]
    fn info_lands_beside_live() {
        let mon = (0, 0, 1920, 1080);
        // 实况窗在右上角 → 信息窗在它左边
        assert_eq!(
            info_default_pos(Some((1536, 24)), 360, 420, 12, 24, mon),
            (1104, 24)
        );
        // 实况窗贴着左缘 → 左边放不下，落它右边
        assert_eq!(
            info_default_pos(Some((0, 40)), 360, 420, 12, 24, mon),
            (372, 40)
        );
        // 屏幕太窄、两边都放不下 → 左上角留白处
        assert_eq!(
            info_default_pos(Some((400, 40)), 360, 420, 12, 24, (0, 0, 800, 600)),
            (24, 24)
        );
        // 实况窗还没建出来 → 左上角留白处
        assert_eq!(info_default_pos(None, 360, 420, 12, 24, mon), (24, 24));
    }
}



