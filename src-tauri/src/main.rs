// 发行构建不弹控制台（与根仓 main.rs 同一口径）。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // 提权闸（ADR-0182）：本 app 的每一条输入线都要管理员，拿不到就直接退出、不留半残窗口。
    // 放在最前面 —— 连单实例判定都不该由非提权进程做（它会写心跳、还有人等唤醒）。
    stronghold_hud_lib::require_admin_or_exit();
    // 运行时闸（ADR-0186）：没有 WebView2 时窗口一个都建不出来，而且 panic 会被
    // `windows_subsystem = "windows"` 吞掉 —— 那种「双击后什么都不发生」必须变成一句人话。
    stronghold_hud_lib::require_webview2_or_exit();
    // 启动判定：已有实例 → 唤醒它并退出（这一步必须在建窗 / 起引擎之前，
    // 否则两个实例会各起一套抓包与内存扫描，还会互抢全局热键）。
    if stronghold_hud_lib::boot_plan() {
        return;
    }
    stronghold_hud_lib::run()
}
