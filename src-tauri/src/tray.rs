// 托盘图标（ADR-0099）：**两个窗口都能藏起来，藏起来之后得有个东西把它们叫回来**。
//
// 为什么非要它：两个窗口都是 `skipTaskbar: true`、`decorations: false`，藏起来之后任务栏、
// 标题栏、Alt+Tab 里都没有痕迹 —— 没有托盘的话「最小化到托盘」就等于「关掉，而且再也找不回来」。
//
// 交互（用户 2026-12-06 定）：
//   · 左键单击 = 信息窗 显示 / 隐藏（最常用的那一下：最小化出去，点一下回来）
//   · 右键菜单 = 信息窗 ✓ / hud ✓ / 退出 HUD
//     `hud` 勾的是**实况窗的用户意图**（和 info 窗应用栏那枚 `hud` 按钮同一份状态）：
//     勾上之后实况窗只在游戏前台时出现（自动隐藏不覆盖用户的选择）。
//
// 勾选状态由 `hud::emit_state` 广播时顺手同步（`sync_menu`），不另起轮询。
use std::sync::Mutex;

use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Wry};

use crate::{hud, log_line};

/// 托盘图标的 id（`app.tray_by_id` 用它；目前只在自检里判断「有没有建起来」）
pub const TRAY_ID: &str = "hud-tray";

const MENU_INFO: &str = "hud-tray-info";
const MENU_HUD: &str = "hud-tray-hud";
const MENU_QUIT: &str = "hud-tray-quit";

/// 两枚勾选菜单项。勾选状态要随窗口可见性变化，所以得一直握着它们的句柄。
static ITEMS: Mutex<Option<(CheckMenuItem<Wry>, CheckMenuItem<Wry>)>> = Mutex::new(None);

/// 建托盘（在 `hud::setup` 之后调：菜单初始勾选要读两个窗口的状态）。
pub fn setup(app: &AppHandle) {
    let info = match CheckMenuItem::with_id(app, MENU_INFO, "信息窗", true, true, None::<&str>) {
        Ok(i) => i,
        Err(e) => {
            log_line(app, &format!("托盘菜单建失败（信息窗）：{e}"));
            return;
        }
    };
    let hud_item = match CheckMenuItem::with_id(
        app,
        MENU_HUD,
        "hud",
        true,
        hud::live_wanted(),
        None::<&str>,
    ) {
        Ok(i) => i,
        Err(e) => {
            log_line(app, &format!("托盘菜单建失败（hud）：{e}"));
            return;
        }
    };
    let quit = match MenuItem::with_id(app, MENU_QUIT, "退出 HUD", true, None::<&str>) {
        Ok(i) => i,
        Err(e) => {
            log_line(app, &format!("托盘菜单建失败（退出）：{e}"));
            return;
        }
    };
    let sep = match PredefinedMenuItem::separator(app) {
        Ok(s) => s,
        Err(e) => {
            log_line(app, &format!("托盘菜单建失败（分隔线）：{e}"));
            return;
        }
    };
    let menu = match Menu::with_items(app, &[&info, &hud_item, &sep, &quit]) {
        Ok(m) => m,
        Err(e) => {
            log_line(app, &format!("托盘菜单建失败：{e}"));
            return;
        }
    };

    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("卫戍 HUD")
        .menu(&menu)
        // 左键留给「切信息窗」：菜单只在右键出（Windows 的惯例是左键点图标 = 打开主窗）
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            MENU_INFO => hud::toggle_info(app),
            MENU_HUD => hud::set_live_wanted(app, !hud::live_wanted()),
            MENU_QUIT => {
                log_line(app, "托盘菜单：退出 HUD");
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                hud::toggle_info(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }

    match builder.build(app) {
        Ok(_) => {
            hud::note_tray_ok(true);
            log_line(app, "托盘图标已建：左键切信息窗，右键菜单有 信息窗 / hud / 退出");
            *ITEMS.lock().unwrap_or_else(|e| e.into_inner()) = Some((info, hud_item));
            sync_menu(app);
        }
        Err(e) => {
            hud::note_tray_ok(false);
            log_line(app, &format!("托盘图标建失败（「最小化到托盘」会变成找不回来）：{e}"));
        }
    }
}

/// 菜单勾选跟着状态走：`信息窗` = 它此刻可见吗；`hud` = 实况窗的用户意图。
///
/// ⚠️ 句柄**先克隆出来、解锁之后再 `set_checked`**：`set_checked` 会切到主线程等结果，
/// 主线程这时也可能正在 `sync_menu` 里等这把锁 —— 握着锁等主线程就是死锁。
pub fn sync_menu(app: &AppHandle) {
    let items = {
        let guard = ITEMS.lock().unwrap_or_else(|e| e.into_inner());
        guard.as_ref().map(|(i, h)| (i.clone(), h.clone()))
    };
    let Some((info, hud_item)) = items else { return };
    let _ = info.set_checked(hud::info_visible(app));
    let _ = hud_item.set_checked(hud::live_wanted());
}
