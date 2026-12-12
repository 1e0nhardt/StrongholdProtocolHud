//! 游戏画面上的**路线覆盖层**（`docs/adr/0071`）。
//!
//! 用户 2026-12-03：「准备阶段，点击当回合的飞行怪卡片上的路线按钮，就直接在游戏画面上搞一个
//! 透明的覆盖层，用标定的数据将路线直接显示在游戏画面上」。
//!
//! 这一层只做三件事，**不读游戏内存、不挂钩子、不注入**：
//!   ① 找到游戏窗口的客户区（`Arknights.exe` 的主窗口）；
//!   ② 把 `hud-overlay` 窗摆到那块矩形上（物理像素，DPI 无关）；
//!   ③ 把前端算好的「底图像素坐标」原样转给覆盖层窗（`route-overlay` 事件）。
//!
//! 摆位失败（游戏没开 / 找不到窗口）时退回**主显示器**：宁可整屏铺一层透明的，也不把路线画到
//! 半个屏幕上。窗口是**点击穿透**的（`ignore_cursor_events(true)`），盖在游戏上但不吃鼠标。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize};

const OVERLAY_LABEL: &str = "hud-overlay";
const GAME_EXE: &str = "Arknights";

/// 覆盖层窗口的物理矩形（左上角 + 尺寸）
#[derive(Clone, Copy, Default)]
struct Rect {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

impl Rect {
    fn same_as(&self, other: &Rect) -> bool {
        self.x == other.x && self.y == other.y && self.w == other.w && self.h == other.h
    }
}

/// 最近一次交给覆盖层的载荷（窗口挂载得比事件晚时靠它补一份）
static LAST: Mutex<Option<Value>> = Mutex::new(None);
static VISIBLE: AtomicBool = AtomicBool::new(false);
static LAST_RECT: Mutex<Option<Rect>> = Mutex::new(None);

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RectOut {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlayState {
    visible: bool,
    payload: Option<Value>,
    rect: Option<RectOut>,
}

fn state() -> OverlayState {
    let payload = LAST.lock().ok().and_then(|g| g.clone());
    let rect = LAST_RECT.lock().ok().and_then(|g| {
        g.map(|r| RectOut {
            x: r.x,
            y: r.y,
            width: r.w,
            height: r.h,
        })
    });
    OverlayState {
        visible: VISIBLE.load(Ordering::SeqCst),
        payload,
        rect,
    }
}

fn overlay_win(app: &AppHandle) -> Option<tauri::WebviewWindow> {
    app.get_webview_window(OVERLAY_LABEL)
}

/// 启动时把覆盖层藏好（它在 `tauri.conf.json` 里就是 `visible: false`，这里再兜一次）。
pub fn setup(app: &AppHandle) {
    if let Some(w) = overlay_win(app) {
        let _ = w.hide();
    }
}

/// 找游戏窗口的客户区（物理像素）。找不到 = `None`。
#[cfg(windows)]
fn game_client_rect() -> Option<Rect> {
    let ((x, y, w, h), _) = game_window()?;
    Some(Rect { x, y, w, h })
}

/// 游戏主窗口的 `(客户区屏幕矩形, 窗口句柄)`。截图（ADR-0124）也要用，所以单独抽出来。
#[cfg(windows)]
pub(crate) fn game_window() -> Option<((i32, i32, i32, i32), isize)> {
    use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClientRect, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible,
    };

    struct Ctx {
        pid: u32,
        best: HWND,
        area: i64,
    }

    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> windows_sys::Win32::Foundation::BOOL {
        let ctx = &mut *(l as *mut Ctx);
        let mut owner = 0u32;
        GetWindowThreadProcessId(h, &mut owner);
        if owner == ctx.pid && IsWindowVisible(h) != 0 {
            let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            if GetWindowRect(h, &mut r) != 0 {
                let a = ((r.right - r.left) as i64) * ((r.bottom - r.top) as i64);
                if a > ctx.area {
                    ctx.area = a;
                    ctx.best = h;
                }
            }
        }
        1
    }

    // 进程名 → pid（TOOLHELP 快照；对提权进程也只要能枚举到就行）
    let pid = unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
            return None;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut found = None;
        if Process32FirstW(snap, &mut e) != 0 {
            loop {
                let name: String = e
                    .szExeFile
                    .iter()
                    .take_while(|c| **c != 0)
                    .map(|c| *c as u8 as char)
                    .collect();
                if name.eq_ignore_ascii_case(&format!("{GAME_EXE}.exe")) {
                    found = Some(e.th32ProcessID);
                    break;
                }
                if Process32NextW(snap, &mut e) == 0 {
                    break;
                }
            }
        }
        windows_sys::Win32::Foundation::CloseHandle(snap);
        found?
    };

    unsafe {
        let mut ctx = Ctx { pid, best: std::ptr::null_mut(), area: 0 };
        EnumWindows(Some(each), &mut ctx as *mut Ctx as LPARAM);
        if ctx.best.is_null() {
            return None;
        }
        let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        if GetClientRect(ctx.best, &mut rc) == 0 {
            return None;
        }
        let mut origin = POINT { x: 0, y: 0 };
        if ClientToScreen(ctx.best, &mut origin) == 0 {
            return None;
        }
        let w = rc.right - rc.left;
        let h = rc.bottom - rc.top;
        if w <= 0 || h <= 0 {
            return None;
        }
        Some(((origin.x, origin.y, w, h), ctx.best as isize))
    }
}

#[cfg(not(windows))]
fn game_client_rect() -> Option<Rect> {
    None
}

#[cfg(not(windows))]
pub(crate) fn game_window() -> Option<((i32, i32, i32, i32), isize)> {
    None
}

/// 覆盖层该盖住的那块屏：游戏客户区优先，找不到就用主显示器。
fn target_rect(app: &AppHandle) -> Option<Rect> {
    if let Some(r) = game_client_rect() {
        return Some(r);
    }
    let mon = app.primary_monitor().ok().flatten()?;
    let pos = mon.position();
    let size = mon.size();
    Some(Rect {
        x: pos.x as i32,
        y: pos.y as i32,
        w: size.width as i32,
        h: size.height as i32,
    })
}

/// 摆位置 + 尺寸（**先摆好再 show**，否则会先在屏幕中间闪一下）。
fn place(app: &AppHandle, win: &tauri::WebviewWindow) -> Option<Rect> {
    let rect = target_rect(app)?;
    let _ = win.set_position(PhysicalPosition::new(rect.x, rect.y));
    let _ = win.set_size(PhysicalSize::new(rect.w.max(1) as u32, rect.h.max(1) as u32));
    if let Ok(mut g) = LAST_RECT.lock() {
        *g = Some(rect);
    }
    Some(rect)
}

/// 只收起、不返回状态（HUD 隐藏 / 退出时用）。
pub fn hide_now(app: &AppHandle) {
    if let Some(win) = overlay_win(app) {
        let _ = win.hide();
    }
    VISIBLE.store(false, Ordering::SeqCst);
}

/// 把路线铺到游戏画面上。
#[tauri::command]
pub fn show_route_overlay(app: AppHandle, payload: Value) -> Result<OverlayState, String> {
    let win = overlay_win(&app).ok_or("覆盖层窗口不存在")?;
    let rect = place(&app, &win);
    if let Ok(mut g) = LAST.lock() {
        *g = Some(payload.clone());
    }
    // 点击穿透：覆盖层只是画，鼠标要透给游戏
    let _ = win.set_ignore_cursor_events(true);
    let _ = win.set_always_on_top(true);
    win.show().map_err(|e| e.to_string())?;
    VISIBLE.store(true, Ordering::SeqCst);
    // 一行诊断：首测「线没画在棋盘上」时，先看它盖的是哪块屏、画的是哪张场地
    let key = payload.get("stageKey").and_then(|v| v.as_str()).unwrap_or("?");
    let where_ = rect
        .map(|r| format!("{},{} {}x{}", r.x, r.y, r.w, r.h))
        .unwrap_or_else(|| "未取到窗口".into());
    crate::log_line(&app, &format!("[overlay] show {key} rect={where_}"));
    // 窗口自己会先拉一次快照（`route_overlay_state`），这条事件只是省掉一次往返
    let _ = app.emit_to(OVERLAY_LABEL, "route-overlay", payload);
    Ok(state())
}

/// 收起覆盖层：窗口留着（下次 show 不再重建 webview）。
#[tauri::command]
pub fn hide_route_overlay(app: AppHandle) -> Result<OverlayState, String> {
    if let Some(win) = overlay_win(&app) {
        let _ = win.hide();
    }
    VISIBLE.store(false, Ordering::SeqCst);
    Ok(state())
}

/// 覆盖层当前状态（窗口挂载时补一次快照）。
#[tauri::command]
pub fn route_overlay_state() -> OverlayState {
    state()
}

/// 游戏窗口被拖走 / 改分辨率时跟着走：只在覆盖层可见时每 1 s 对一次几何。
///
/// 不跟的话，窗口化玩游戏时把游戏拖到副屏，路线会留在原来的位置 —— 那时玩家只会觉得
/// 「它画错了」，不会想到是没跟窗口。
pub fn start_watch(app: AppHandle) {
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_millis(1000));
        if !VISIBLE.load(Ordering::SeqCst) {
            continue;
        }
        let Some(win) = overlay_win(&app) else { continue };
        let Some(want) = target_rect(&app) else { continue };
        let now = LAST_RECT.lock().ok().and_then(|g| *g);
        if now.map(|r| r.same_as(&want)).unwrap_or(false) {
            continue;
        }
        place(&app, &win);
    });
}

/// 诊断用：覆盖层当前盖住哪块屏（物理像素），null = 连主显示器都读不到。
#[tauri::command]
pub fn route_overlay_rect(app: AppHandle) -> Option<RectOut> {
    target_rect(&app).map(|r| RectOut {
        x: r.x,
        y: r.y,
        width: r.w,
        height: r.h,
    })
}
