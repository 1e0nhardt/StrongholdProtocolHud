//! 游戏画面截图（ADR-0124）：按一下键 / 点一下按钮 → 抓一张**游戏客户区** → 存 PNG + 同名 JSON。
//!
//! 为什么要它：机位几何原来是靠「四点标定」（ADR-0120）在现场点四个棋盘角算的，实机里太不稳
//! （窗口取不到焦点、第二次点不动、标定期间游戏换相位……）。改成离线定常量：
//! 用户手动截几张图（这张 JSON 会记下当时的场地 / 相位 / 相机位姿），常量由截图反解，
//! 反解过程能复核、能重来，也不需要在游戏里「点得准」。
//!
//! 截的是**屏幕**上那块区域（先 `PrintWindow`，全黑再退回桌面 BitBlt）：
//! 游戏是 DWM 合成的，直接 `BitBlt` 窗口 DC 通常拿到黑图。

use std::path::PathBuf;

use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

/// 截图目录：`<appdata>/shots/`（与 `matches/` 同级，便于一起打包取证）
fn shots_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let base = app.path().app_data_dir().map_err(|e| e.to_string())?;
    let dir = base.join("shots");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

/// 本地时间戳（`YYYYmmdd-HHMMSS`），只为了文件名好认 —— 不用 chrono，直接问 Win32。
#[cfg(windows)]
fn stamp() -> (String, String) {
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    unsafe {
        let mut t: windows_sys::Win32::Foundation::SYSTEMTIME = std::mem::zeroed();
        GetLocalTime(&mut t);
        let name = format!(
            "{:04}{:02}{:02}-{:02}{:02}{:02}",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
        );
        let iso = format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
        );
        (name, iso)
    }
}

#[cfg(not(windows))]
fn stamp() -> (String, String) {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    (format!("{n}"), format!("{n}"))
}

/// 抓一帧：`(x, y, w, h)` 是**屏幕物理像素**里的客户区矩形。
///
/// 先 `PrintWindow(PW_RENDERFULLCONTENT)`（DWM 合成的内容也能拿到），整张全黑就退回
/// 「桌面 DC + BitBlt」。返回 `RGB8` 像素 + 来源标记。
#[cfg(windows)]
fn grab(hwnd: isize, x: i32, y: i32, w: i32, h: i32) -> Result<(Vec<u8>, &'static str), String> {
    use windows_sys::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits,
        SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CAPTUREBLT, DIB_RGB_COLORS, HGDIOBJ,
        SRCCOPY,
    };

    if w <= 0 || h <= 0 {
        return Err("游戏客户区尺寸为 0（窗口最小化了？）".into());
    }
    unsafe {
        let screen = GetDC(std::ptr::null_mut());
        if screen.is_null() {
            return Err("GetDC(桌面) 失败".into());
        }
        let mem = CreateCompatibleDC(screen);
        if mem.is_null() {
            return Err("CreateCompatibleDC 失败".into());
        }
        let bmp = CreateCompatibleBitmap(screen, w, h);
        if bmp.is_null() {
            return Err("CreateCompatibleBitmap 失败".into());
        }
        let old = SelectObject(mem, bmp as HGDIOBJ);

        // ① PrintWindow：窗口被别的窗口盖住也照抓（DWM 会给一份完整内容）
        let mut source = "printwindow";
        let printed = print_window(hwnd as _, mem) != 0;
        // ② 退路：桌面 DC 上直接 BitBlt 那块矩形（要求游戏在最前面）
        if !printed || is_blank(mem, w, h) {
            source = "screen";
            let ok = BitBlt(mem, 0, 0, w, h, screen, x, y, SRCCOPY | CAPTUREBLT) != 0;
            if !ok {
                SelectObject(mem, old);
                let _ = DeleteObject(bmp as _);
                let _ = DeleteDC(mem);
                return Err("BitBlt 失败".into());
            }
        }

        let mut bi: BITMAPINFO = std::mem::zeroed();
        bi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            // 负高度 = 自上而下（不写负号的话图像是上下颠倒的）
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            biSizeImage: (w * h * 4) as u32,
            ..std::mem::zeroed()
        };
        let mut buf = vec![0u8; (w as usize) * (h as usize) * 4];
        let lines = GetDIBits(
            mem,
            bmp,
            0,
            h as u32,
            buf.as_mut_ptr() as *mut _,
            &mut bi,
            DIB_RGB_COLORS,
        );
        SelectObject(mem, old);
        let _ = DeleteObject(bmp as _);
        let _ = DeleteDC(mem);
        if lines == 0 {
            return Err("GetDIBits 失败".into());
        }
        // BGRA → RGB
        let mut rgb = Vec::with_capacity((w as usize) * (h as usize) * 3);
        for px in buf.chunks_exact(4) {
            rgb.push(px[2]);
            rgb.push(px[1]);
            rgb.push(px[0]);
        }
        if rgb.iter().all(|b| *b == 0) {
            return Err("抓到的是全黑图（独占全屏抓不到；请用无边框窗口）".into());
        }
        Ok((rgb, source))
    }
}

/// `PrintWindow(hwnd, hdc, PW_RENDERFULLCONTENT)`。
///
/// windows-sys 0.59 的 `WindowsAndMessaging` 里没有这个导出（它在 user32 里），
/// 所以运行时取一次地址 —— 取不到就当没这个能力，退回桌面 BitBlt。
#[cfg(windows)]
unsafe fn print_window(hwnd: isize, hdc: windows_sys::Win32::Graphics::Gdi::HDC) -> i32 {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
    type Fn = unsafe extern "system" fn(isize, windows_sys::Win32::Graphics::Gdi::HDC, u32) -> i32;
    let user32 = GetModuleHandleA(c"user32.dll".as_ptr() as *const u8);
    if user32.is_null() {
        return 0;
    }
    let Some(p) = GetProcAddress(user32, c"PrintWindow".as_ptr() as *const u8) else {
        return 0;
    };
    let f: Fn = std::mem::transmute(p);
    f(hwnd, hdc, 2 /* PW_RENDERFULLCONTENT */)
}

/// 在一块 GDI 位图上抽若干像素：全 0 就当 `PrintWindow` 没画出东西。
#[cfg(windows)]
unsafe fn is_blank(mem: windows_sys::Win32::Graphics::Gdi::HDC, w: i32, h: i32) -> bool {
    use windows_sys::Win32::Graphics::Gdi::GetPixel;
    let pts = [
        (w / 4, h / 4),
        (w / 2, h / 2),
        (w * 3 / 4, h / 4),
        (w / 4, h * 3 / 4),
        (w * 3 / 4, h * 3 / 4),
        (w / 2, h / 8),
    ];
    let mut nonzero = 0;
    for (px, py) in pts {
        let c = GetPixel(mem, px, py);
        if c != u32::MAX && c != 0 {
            nonzero += 1;
        }
    }
    nonzero == 0
}

/// **截图**：抓一张游戏客户区，PNG 与同名 JSON 一起落到 `<appdata>/shots/`。
///
/// `meta` 由前端给（场地 / 相位 / 相机位姿 / 回合 / 分辨率……），这里只补充截图自身的信息
/// （文件名、时间、抓取来源、实际像素尺寸）。返回 PNG 的绝对路径。
#[tauri::command]
pub fn overlay_shot(app: AppHandle, meta: Value) -> Result<String, String> {
    let (rect, hwnd) = crate::overlay::game_window().ok_or("没找到游戏窗口（游戏没开？）")?;
    let (rgb, source) = grab(hwnd as isize, rect.0, rect.1, rect.2, rect.3)?;
    let img: image::RgbImage =
        image::ImageBuffer::<image::Rgb<u8>, _>::from_raw(rect.2 as u32, rect.3 as u32, rgb)
            .ok_or("像素缓冲尺寸对不上")?;
    let dir = shots_dir(&app)?;
    let (stamp, iso) = stamp();
    let png = dir.join(format!("shot-{stamp}.png"));
    img.save(&png).map_err(|e| e.to_string())?;

    // 同名 JSON：这张图「是在什么状态下截的」—— 离线定常量全靠它
    let mut doc = if meta.is_object() { meta } else { json!({}) };
    if let Some(o) = doc.as_object_mut() {
        o.insert("file".into(), json!(png.file_name().and_then(|s| s.to_str()).unwrap_or("")));
        o.insert("filePath".into(), json!(png.to_string_lossy()));
        o.insert("ts".into(), json!(iso));
        o.insert(
            "client".into(),
            json!({ "x": rect.0, "y": rect.1, "w": rect.2, "h": rect.3 }),
        );
        o.insert(
            "capture".into(),
            json!({ "w": img.width(), "h": img.height(), "source": source }),
        );
    }
    let json_path = dir.join(format!("shot-{stamp}.json"));
    std::fs::write(&json_path, serde_json::to_vec_pretty(&doc).unwrap_or_default())
        .map_err(|e| e.to_string())?;
    crate::log_line(
        &app,
        &format!(
            "[shot] {} {}x{} via {} → {}",
            png.file_name().and_then(|s| s.to_str()).unwrap_or(""),
            img.width(),
            img.height(),
            source,
            png.to_string_lossy()
        ),
    );
    Ok(png.to_string_lossy().into_owned())
}
