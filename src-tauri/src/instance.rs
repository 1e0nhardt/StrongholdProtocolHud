//! 单实例：实例心跳 + 「再次启动」的唤醒通道（见 `docs/adr/0010-single-instance-and-wake.md`）。
//!
//! 为什么需要它（2026-09-27 用户反馈「`pnpm tauri build` 出来的 exe 点击后没反应，只能在任务管理器
//! 里看到进程」）：提权启动是「先起一个普通权限的 launcher → 由它触发计划任务拉起提权实例 →
//! launcher 自己退出」。这条链有个空洞：**已经有实例在跑时，再点 exe 会静默什么都不做**——
//! 计划任务是 `MultipleInstancesPolicy=IgnoreNew`，第二次 `/run` 被任务计划程序直接拒掉
//! （任务 Last Result = 0x800710E0），而 launcher 认为「已成功触发」就退出了：
//! 既没有新窗口、也没有任何提示，任务管理器里只剩那个早就在跑的进程。
//!
//! 所以 launcher 与实例之间需要一条**跨权限**通道（提权实例是 High 完整性，launcher 是 Medium；
//! UIPI 会拦掉窗口消息，但同一个用户、同一个目录下的文件两边都能读写——实测提权实例写的 app.log，
//! 普通权限进程照样追加成功）：
//!
//! - `instance.json`：**实例心跳**（pid + 时间戳），实例每 [`HEARTBEAT_INTERVAL_MS`] 写一次。
//!   launcher 读它就知道「有没有实例在跑」，不需要窗口消息、也不需要 `schtasks /query`。
//! - `wake.request`：**唤醒请求**，launcher 写、实例消费。实例收到就把主面板调到前台，
//!   于是「再点一次 exe」永远有反应（而不是像以前那样消失得无声无息）。

use std::path::PathBuf;

/// 与 `tauri.conf.json` 的 `identifier` 一致：app_data_dir() 就是 `%APPDATA%/<identifier>`。
/// `scripts/verify_launch.mjs` 会把这两个值对拍，改名时漏一处会红。
pub const IDENTIFIER: &str = "com.arknights.strongholdhud";

/// 当前构建的「模式」。心跳与唤醒请求都带上它，**只认同模式的实例**：
/// 开发时 `tauri dev`（debug 二进程）与平时双击的 release 二进程共用同一个 `%APPDATA%`，
/// 若不区分，跑着 release 实例时再 `pnpm tauri dev` 会只唤醒 release 实例然后退出
/// ——`tauri dev` 的 vite dev server 随之关掉，前端改动「看不到」，正是 2026-09-26 踩过的坑。
/// 代价（明确接受）：开发时 release 实例与 dev 实例可以并存（两个桌宠），那是开发者自己的上下文。
#[cfg(debug_assertions)]
pub const MODE: &str = "dev";
#[cfg(not(debug_assertions))]
pub const MODE: &str = "release";

/// 实例心跳文件（实例写、launcher 读）。**文件名带构建模式**：
/// dev 与 release 实例共用同一个 `%APPDATA%`，用一个文件会互相覆盖——
/// 那会让「正在跑的 release 实例」在 dev 实例写心跳之后读不到，于是双击又开出一份。
pub fn instance_file(mode: &str) -> String {
    format!("instance.{mode}.json")
}
/// 唤醒请求文件（launcher 写、实例消费后删除）。同样带构建模式，互不打扰。
pub fn wake_file(mode: &str) -> String {
    format!("wake.{mode}.request")
}
/// 配置文件
pub const CONFIG_FILE: &str = "config.json";

/// 心跳间隔：实例每 2s 写一次心跳文件（`instance.<mode>.json`）。
/// 心跳由**独立线程**写（不经过主线程消息泵），所以即使界面卡住、主线程被堵，
/// 心跳照样跳——「进程还活着」这件事必须由进程本身回答，而不是由它的界面回答。
pub const HEARTBEAT_INTERVAL_MS: u64 = 2000;
/// 心跳过期阈值：超过这么久没人更新，就当「没有实例在跑」。取 3 倍心跳间隔，
/// 容得下写文件偶发卡顿，又短到不会让用户点了 exe 却等在一个已经死掉的实例上。
pub const HEARTBEAT_STALE_MS: u64 = 6000;
/// 实例轮询唤醒请求（`wake.<mode>.request`）的间隔（一次 `metadata` 调用，代价可以忽略）
pub const WAKE_POLL_MS: u64 = 700;
/// launcher 触发提权后最多等多久「新实例的心跳」出现。等不到就不认这次交接
/// （回退 UAC，再不行留在当前进程跑），避免又回到「静默什么都没发生」。
/// debug 构建不提权、用不到它，显式允许「看起来没人用」。
#[allow(dead_code)]
pub const INSTANCE_WAIT_MS: u64 = 4000;

/// 单实例涉及的全部路径。一次算好，避免各处拼 `%APPDATA%`。
///
/// 日志文件路径不在这里：`log_boot` 走 `dir`（ADR-0184 把两条入口收进同一个 `append_log`），
/// 需要完整路径的地方用 `dir.join("app.log")`。
#[derive(Clone, Debug)]
pub struct Paths {
    pub dir: PathBuf,
    pub instance: PathBuf,
    pub wake: PathBuf,
    /// 只在 release 的提权判定里读（`boot_plan`），debug 下没人读
    #[allow(dead_code)]
    pub config: PathBuf,
}

impl Paths {
    fn new(dir: PathBuf) -> Self {
        Self {
            instance: dir.join(instance_file(MODE)),
            wake: dir.join(wake_file(MODE)),
            config: dir.join(CONFIG_FILE),
            dir,
        }
    }
}

/// 数据目录 = `%APPDATA%/<identifier>`（与 Tauri 的 `app_data_dir()` 同一处）。
/// 提权前后的进程都会走到这里：**launcher 在进 Tauri 之前就要用到它**（写启动判定日志 / 读心跳），
/// 所以不能依赖 `AppHandle`。
pub fn dir_from(appdata: Option<std::ffi::OsString>) -> Option<PathBuf> {
    Some(PathBuf::from(appdata?).join(IDENTIFIER))
}

/// 当前进程的数据目录；环境里没有 APPDATA（非 Windows / 极简环境）时返回 None。
pub fn paths() -> Option<Paths> {
    dir_from(std::env::var_os("APPDATA")).map(Paths::new)
}

/// 用给定目录拼路径（单测用）。
#[cfg(test)]
pub fn paths_in(dir: &std::path::Path) -> Paths {
    Paths::new(dir.to_path_buf())
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// 写一次心跳（pid + 时间戳 + 构建模式）。返回是否写成功。
pub fn write_heartbeat(paths: &Paths, pid: u32) -> bool {
    if std::fs::create_dir_all(&paths.dir).is_err() {
        return false;
    }
    let body = format!(r#"{{"pid":{pid},"at":{},"mode":"{MODE}"}}"#, now_ms());
    std::fs::write(&paths.instance, body).is_ok()
}

/// 心跳判定（**纯逻辑**，`now` / `mode` 由调用方给，便于在测试里对拍边界）：
/// 文件存在、能解析出 pid/at、**mode 与当前构建一致**、且 `now - at <= HEARTBEAT_STALE_MS`
/// → 认为（同模式的）实例在跑。
pub fn live_pid_from(body: &str, now: u64, mode: &str) -> Option<u32> {
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    let pid = v.get("pid")?.as_u64()? as u32;
    let at = v.get("at")?.as_u64()?;
    if v.get("mode")?.as_str()? != mode {
        return None;
    }
    if now.saturating_sub(at) <= HEARTBEAT_STALE_MS {
        Some(pid)
    } else {
        None
    }
}

/// 读心跳文件，判断是否有**同模式**的实例在跑；有则返回它的 pid。
pub fn live_instance(paths: &Paths) -> Option<u32> {
    let body = std::fs::read_to_string(&paths.instance).ok()?;
    live_pid_from(&body, now_ms(), MODE)
}

/// 写唤醒请求（launcher 侧）：告诉已有实例「有人又点了一次 exe，把界面带到前台」。
pub fn request_wake(paths: &Paths, pid: u32) -> bool {
    if std::fs::create_dir_all(&paths.dir).is_err() {
        return false;
    }
    let body = format!(r#"{{"pid":{pid},"at":{},"mode":"{MODE}"}}"#, now_ms());
    std::fs::write(&paths.wake, body).is_ok()
}

/// 消费唤醒请求（实例侧）：有就删掉；只有 `mode` 与本实例一致时才返回发起者 pid。
/// 先删后返回：同一秒内的重复请求不会让面板反复抢焦点。
/// 别的构建模式留下的请求（例如刚 `tauri dev` 过）直接丢掉，不让它把本实例弹到前台。
pub fn take_wake(paths: &Paths, mode: &str) -> Option<u32> {
    let body = std::fs::read_to_string(&paths.wake).ok()?;
    let _ = std::fs::remove_file(&paths.wake);
    let v: serde_json::Value = serde_json::from_str(&body).ok()?;
    if v.get("mode")?.as_str()? != mode {
        return None;
    }
    v.get("pid")?.as_u64().map(|p| p as u32)
}

/// 清掉唤醒请求（实例启动时调用）：上一次没人消费的请求不能让新实例一上来就把自己弹到前台。
pub fn clear_wake(paths: &Paths) {
    let _ = std::fs::remove_file(&paths.wake);
}

/// 删掉心跳文件（实例正常退出时调用）。
///
/// 为什么：心跳只在进程活着时才有意义。**被杀时没人能删**（所以判定方还必须看 pid 是否真活着，
/// 见 `win::pid_alive`），但正常退出（用户点「退出助手」/ Alt+F4 确认 / 系统发起关闭）时删掉它，
/// 下一次点 exe 就能立刻开新实例，而不是等心跳过期。
pub fn clear_heartbeat(paths: &Paths) {
    let _ = std::fs::remove_file(&paths.instance);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_paths(tag: &str) -> Paths {
        let dir = std::env::temp_dir().join(format!("akn_instance_test_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        paths_in(&dir)
    }

    #[test]
    fn dir_is_appdata_plus_identifier() {
        let d = dir_from(Some(std::ffi::OsString::from("C:\\Users\\x\\AppData\\Roaming"))).unwrap();
        assert!(d.ends_with(IDENTIFIER));
        assert!(d.starts_with("C:\\Users\\x\\AppData\\Roaming"));
        assert!(dir_from(None).is_none());
    }

    #[test]
    fn freshness_boundary() {
        let body = r#"{"pid":42,"at":1000,"mode":"release"}"#;
        assert_eq!(live_pid_from(body, 1000, "release"), Some(42));
        assert_eq!(live_pid_from(body, 1000 + HEARTBEAT_STALE_MS, "release"), Some(42));
        assert_eq!(live_pid_from(body, 1001 + HEARTBEAT_STALE_MS, "release"), None);
        // 时间戳跑到未来（时钟回拨）不能当成「刚跳过」，否则会永远叫不醒新实例
        assert_eq!(live_pid_from(body, 999, "release"), Some(42));
        assert_eq!(live_pid_from("not json", 1000, "release"), None);
        assert_eq!(live_pid_from(r#"{"pid":42,"at":1000}"#, 1000, "release"), None);
    }

    #[test]
    fn heartbeat_file_name_carries_build_mode() {
        assert_eq!(instance_file("release"), "instance.release.json");
        assert_eq!(wake_file("dev"), "wake.dev.request");
        // 本进程用的路径也带自己的模式（dev 与 release 不互相覆盖心跳）
        let p = paths_in(std::path::Path::new("C:\\x"));
        assert!(p.instance.to_string_lossy().ends_with(&instance_file(MODE)));
        assert!(p.wake.to_string_lossy().ends_with(&wake_file(MODE)));
    }

    #[test]
    fn only_same_build_mode_counts() {
        // `tauri dev` 与 release 共用 %APPDATA%：不同模式的实例互不相认，
        // 否则跑着 release 实例时 `pnpm tauri dev` 会只唤醒它然后自己退出（vite dev server 随之关掉）
        let hb = r#"{"pid":42,"at":1000,"mode":"dev"}"#;
        assert_eq!(live_pid_from(hb, 1000, "dev"), Some(42));
        assert_eq!(live_pid_from(hb, 1000, "release"), None);
        let p = temp_paths("mode");
        assert!(request_wake(&p, 9)); // 本进程的 MODE
        assert_eq!(take_wake(&p, MODE), Some(9));
        assert!(request_wake(&p, 9));
        assert_eq!(take_wake(&p, "另一种模式"), None, "别的模式的请求要丢掉");
        assert!(!p.wake.exists(), "丢掉也要把文件删掉，免得每次轮询都读它");
        let _ = std::fs::remove_dir_all(&p.dir);
    }

    #[test]
    fn heartbeat_roundtrip_and_staleness() {
        let p = temp_paths("hb");
        assert_eq!(live_instance(&p), None, "没有心跳文件时应当认为没有实例");
        assert!(write_heartbeat(&p, 1234));
        assert_eq!(live_instance(&p), Some(1234));
        assert!(
            std::fs::read_to_string(&p.instance).unwrap().contains(MODE),
            "心跳要带上本构建的模式"
        );
        // 把时间戳推到过期
        std::fs::write(&p.instance, r#"{"pid":1234,"at":1,"mode":"x"}"#).unwrap();
        assert_eq!(live_instance(&p), None);
        let _ = std::fs::remove_dir_all(&p.dir);
    }

    #[test]
    fn wake_is_taken_once() {
        let p = temp_paths("wake");
        clear_wake(&p);
        assert_eq!(take_wake(&p, MODE), None);
        assert!(request_wake(&p, 777));
        assert!(p.wake.exists());
        assert_eq!(take_wake(&p, MODE), Some(777));
        assert!(!p.wake.exists(), "消费后必须删掉，否则面板会被反复抢焦点");
        assert_eq!(take_wake(&p, MODE), None);
        let _ = std::fs::remove_dir_all(&p.dir);
    }

    #[test]
    fn clear_wake_removes_stale_request() {
        let p = temp_paths("clear");
        assert!(request_wake(&p, 1));
        clear_wake(&p);
        assert!(!p.wake.exists());
        clear_wake(&p); // 幂等
        let _ = std::fs::remove_dir_all(&p.dir);
    }

    #[test]
    fn heartbeat_is_cleared_on_clean_exit() {
        let p = temp_paths("hbclear");
        assert!(write_heartbeat(&p, 4242));
        assert!(p.instance.exists());
        clear_heartbeat(&p);
        assert!(
            !p.instance.exists(),
            "退出时删掉心跳：下一次点 exe 才不用等它过期（被杀时删不掉，那条路由 pid_alive 兜住）"
        );
        clear_heartbeat(&p); // 幂等
        let _ = std::fs::remove_dir_all(&p.dir);
    }

    /// 「心跳还在、进程已经没了」必须能被识破：心跳文件只证明**曾经**有个进程在跑。
    /// 这一条直接决定「退出后 6 秒内再点 exe 会不会什么都不发生」。
    #[cfg(target_os = "windows")]
    #[test]
    fn pid_alive_tells_living_from_dead() {
        assert!(crate::win::pid_alive(std::process::id()), "自己一定活着");
        assert!(!crate::win::pid_alive(0), "pid 0 不是用户进程");
        assert!(
            !crate::win::pid_alive(0xFFFF_FFF0),
            "一个不存在的 pid 必须判为「不在」"
        );
    }
}
