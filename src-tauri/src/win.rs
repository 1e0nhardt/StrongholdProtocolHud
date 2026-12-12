// Windows 平台辅助：管理员权限检测、进程存活 / 前台判定、前台全屏检测。
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, RECT, STILL_ACTIVE};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows_sys::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetExitCodeProcess, OpenProcess, OpenProcessToken,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId,
};

const TOKEN_QUERY: u32 = 0x0008;

/// 【诊断 / 单实例】这个 pid 现在还活着吗。
///
/// 为什么需要它：`instance.<mode>.json` 是**心跳文件**，进程被杀（任务管理器「结束任务」/
/// 从任务计划强行结束）时没人来删它，于是**退出后 6 秒内再点 exe 会被判成「已有实例在跑」**——
/// launcher 写个唤醒请求就退出，用户看到的是「点了 exe 什么都没发生」，只好再点几次
/// （2026-09-27 用户实测遇到；多点的那些下落在刚冒出来的窗口上，还可能误触菜单里的退出项）。
/// 心跳回答「进程还在不在」，那就必须真的去看进程，而不是只看文件时间戳。
/// 用 `PROCESS_QUERY_LIMITED_INFORMATION`：对提权进程也够用，不需要完整权限。
pub fn pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return false;
        }
        let mut code: u32 = 0;
        let ok = GetExitCodeProcess(h, &mut code);
        CloseHandle(h);
        ok != 0 && code == STILL_ACTIVE as u32
    }
}

/// 前台窗口是不是「铺满整块显示器、且不属于本进程」的窗口。
///
/// 用途（2026-09-27 用户报「一直看不见桌宠」）：**独占全屏**的游戏直接呈现自己的呈现链，
/// 绕过 DWM 合成——那种情况下 `alwaysOnTop` 的桌宠也画不到屏幕上，唯一的办法是抢一次前台，
/// 让游戏从独占全屏里退出来。面板一直看得见，正是因为它在显示时会 `set_focus()`。
/// 判据只看几何：占满所在显示器、且不是我们自己的窗口（自己的窗口不算）。
pub fn foreground_fullscreen_excluding(our_pid: u32) -> bool {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return false;
        }
        let mut owner = 0u32;
        GetWindowThreadProcessId(hwnd, &mut owner);
        if owner == our_pid {
            return false;
        }
        let mut wr = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        if GetWindowRect(hwnd, &mut wr) == 0 {
            return false;
        }
        let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if mon.is_null() {
            return false;
        }
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(mon, &mut mi) == 0 {
            return false;
        }
        let m = mi.rcMonitor;
        // 允许一点点误差：有的游戏会比自己那块显示器大 / 小几像素
        let tol = 2;
        wr.left <= m.left + tol
            && wr.top <= m.top + tol
            && wr.right >= m.right - tol
            && wr.bottom >= m.bottom - tol
    }
}

/// 前台窗口属于谁 —— 实况窗自动显隐的判据（ADR-0099）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ForegroundKind {
    /// 游戏本体（`Arknights.exe`）
    Game,
    /// 本 app 自己的窗口：点信息窗把前台抢过来，**不等于离开游戏**（用户 2026-12-06 实机报的：
    /// 在游戏里点一下信息窗，实况窗就被当成「游戏不在前台」藏了）
    SelfApp,
    /// 别的程序（桌面 / 浏览器 / 别的游戏）
    Other,
}

/// 前台窗口属于游戏 / 本 app / 别人。
///
/// 判**进程名**而不是窗口类名 / 尺寸：换分辨率、换窗口化模式时类名与几何都会变，进程名才是它的身份。
///
/// 走 ToolHelp 快照认进程名，**不用** `OpenProcess + QueryFullProcessImageNameW`：
/// 快照看得见提权进程的名字，而 `OpenProcess` 在「HUD 没提权、游戏提权」时会 Access denied ——
/// 那种情况下 HUD 虽然读不了内存，显示逻辑不该跟着一起坏。
/// 只查进程名，不碰游戏内存（硬边界：对游戏只读）。
pub fn foreground_kind() -> ForegroundKind {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return ForegroundKind::Other;
        }
        let mut owner = 0u32;
        GetWindowThreadProcessId(hwnd, &mut owner);
        if owner == 0 {
            return ForegroundKind::Other;
        }
        if owner == std::process::id() {
            return ForegroundKind::SelfApp;
        }
        if game_pids().contains(&owner) {
            ForegroundKind::Game
        } else {
            ForegroundKind::Other
        }
    }
}

/// 游戏进程还开着吗（`Arknights.exe` 在不在进程列表里）。
///
/// 实况窗只在**游戏开着**的时候才可能显示：游戏关掉之后，那几块数据本身就没有意义了，
/// 不该在桌面上留一张空看板。
pub fn game_running() -> bool {
    !game_pids().is_empty()
}

/// 游戏进程的 pid（进程名 `Arknights.exe`；可能不止一个 —— 启动器与本体同名）。
fn game_pids() -> Vec<u32> {
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };

    let mut pids = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return pids;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut e) != 0 {
            loop {
                let name: String = e
                    .szExeFile
                    .iter()
                    .take_while(|c| **c != 0)
                    .map(|c| *c as u8 as char)
                    .collect();
                if name.eq_ignore_ascii_case("Arknights.exe") {
                    pids.push(e.th32ProcessID);
                }
                if Process32NextW(snap, &mut e) == 0 {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    pids
}

/// 当前进程是否已以管理员权限运行。
pub fn is_elevated() -> bool {

    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut size = std::mem::size_of::<TOKEN_ELEVATION>() as u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            &mut elevation as *mut _ as *mut std::ffi::c_void,
            size,
            &mut size,
        );
        let _ = CloseHandle(token);
        ok != 0 && elevation.TokenIsElevated != 0
    }
}
