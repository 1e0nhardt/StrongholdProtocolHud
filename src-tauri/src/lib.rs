//! 卫戍 HUD（StrongholdProtocolHud）—— 独立 app 的壳。
//!
//! 这里只做四件事：
//!   ① 配置（`config.rs`，HUD 自己的 `%APPDATA%\com.arknights.strongholdhud\config.json`）；
//!   ② 命令表（前端 `src/api.ts` 声明的那 39 条，一条不多）；
//!   ③ 启动编排：抓包 → 自动开扫 → 两个窗口 → 热键 → 显示记录板（ADR-0091）；
//!   ④ 诊断日志（`app.log`，与面板同一套口径）。
//!
//! 引擎（`memrounds` / `netsniff`）与窗口逻辑（`hud`）是从面板整块搬过来的，口径未改。

mod config;
mod history;
mod hud;
mod instance;
mod matchfile;
mod memread;
mod memrounds;
mod netsniff;
mod obs;
mod overlay;
mod settlement;
mod shot;
mod snapshot;
mod tray;
mod win;

use std::path::PathBuf;
use std::sync::Mutex;

use config::Config;
use tauri::{Emitter, Manager};

const LOG_FILE: &str = "app.log";
/// 单个日志文件的上限（8 MB）。超过就滚成 `app.log.1` / `app.log.2`，最老的丢掉（ADR-0184）。
///
/// 为什么必须有上限：一个赛季写下来 `app.log` 会长到上百 MB（2026-12-12 实测 124 MB），
/// 用户不会去清，导出诊断时也没法带走。
const LOG_MAX_BYTES: u64 = 8 << 20;
/// 留几份滚过的日志（`app.log.1` … `app.log.<LOG_KEEP>`）。
const LOG_KEEP: usize = 2;

pub struct AppState {
    pub config: Mutex<Config>,
    pub config_path: PathBuf,
}

fn win_of(app: &tauri::AppHandle, label: &str) -> Option<tauri::WebviewWindow> {
    app.get_webview_window(label)
}

/// 这个长度要不要滚（纯函数：单测直接对拍）。
fn rotate_needed(len: u64) -> bool {
    len > LOG_MAX_BYTES
}

/// 滚一遍：`app.log` → `app.log.1` → `app.log.2`，更老的丢掉。
///
/// 失败一律忽略：另一条线程可能正拿着文件句柄（Windows 上 rename 会失败），
/// 下一次写入会再试 —— 日志滚不动也不能拖累主流程。
fn rotate_logs(dir: &std::path::Path) {
    for i in (1..LOG_KEEP).rev() {
        let _ = std::fs::rename(
            dir.join(format!("{LOG_FILE}.{i}")),
            dir.join(format!("{LOG_FILE}.{}", i + 1)),
        );
    }
    let _ = std::fs::rename(dir.join(LOG_FILE), dir.join(format!("{LOG_FILE}.1")));
}

/// 往 `<dir>\app.log` 追加一行（带毫秒时间戳），超上限先滚。
fn append_log(dir: &std::path::Path, msg: &str) {
    use std::io::Write;
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let path = dir.join(LOG_FILE);
    if rotate_needed(std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0)) {
        rotate_logs(dir);
    }
    let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) else {
        return;
    };
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let _ = writeln!(f, "[{ts}] {msg}");
}

/// 把一行写进 `%APPDATA%\com.arknights.strongholdhud\app.log`（失败就算了：日志不能拖累主流程）。
pub(crate) fn log_line(app: &tauri::AppHandle, msg: &str) {
    let Ok(dir) = app.path().app_data_dir() else { return };
    append_log(&dir, msg);
}

/// 还没有 `AppHandle` 时的日志（`instance::paths()` 给的是 `%APPDATA%\<identifier>`）。
pub fn log_boot(msg: &str) {
    let Some(paths) = instance::paths() else { return };
    append_log(&paths.dir, msg);
}

/// 一次性迁移：从面板的 `%APPDATA%\com.arknights.garrison\config.json` 导入 HUD 自己的字段。
///
/// 只在**新配置还不存在**时做（`config_path.exists()` 为假），所以是一次性的；
/// 面板那边的字段留着不动，HUD 也不再回写旧文件。
fn migrate_from_panel(config_path: &std::path::Path, cfg: &mut Config) {
    if config_path.exists() {
        return;
    }
    let Ok(appdata) = std::env::var("APPDATA") else {
        return;
    };
    let old = std::path::Path::new(&appdata)
        .join("com.arknights.garrison")
        .join("config.json");
    let Ok(text) = std::fs::read_to_string(&old) else {
        return;
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
        return;
    };
    let mut migrated = 0;
    if let Some(x) = v.get("hudRun") {
        cfg.hud_run = x.clone();
        migrated += 1;
    }
    if let Some(x) = v.get("hudPos") {
        if let Ok(pos) = serde_json::from_value::<config::PetPos>(x.clone()) {
            cfg.hud_pos = Some(pos);
            migrated += 1;
        }
    }
    if let Some(x) = v.get("act3StageCalibrations") {
        cfg.act3_stage_calibrations = x.clone();
        migrated += 1;
    }
    if migrated > 0 {
        let _ = cfg.save(config_path);
    }
}

#[tauri::command]
fn log_mark(app: tauri::AppHandle, msg: String) {
    log_line(&app, &msg);
}

#[tauri::command]
fn get_config(state: tauri::State<AppState>) -> Config {
    state.config.lock().unwrap().clone()
}

/// 整份保存。位置 / 尺寸 / 这一局的记录由后端或补丁命令维护，这里一律保留服务端现值
/// （两个记录板家族窗口 + 覆盖层各有一份内存副本，谁保存都不能把别人的状态抹掉）。
#[tauri::command]
fn save_config(state: tauri::State<AppState>, config: Config) -> Result<(), String> {
    let path = state.config_path.clone();
    {
        let mut cur = state.config.lock().unwrap();
        let keep = (
            cur.pet_pos.clone(),
            cur.hud_pos.clone(),
            cur.hud_info_pos.clone(),
            cur.hud_info_size,
            cur.hud_run.clone(),
            cur.act3_stage_calibrations.clone(),
            cur.chess_bonus.clone(),
            cur.live_width.clone(),
            cur.live_cards.clone(),
            cur.hotkeys.clone(),
        );
        // OBS 浏览器源（ADR-0226）也由服务端拥有：整份配置写入不能把开关 / 端口改回旧值
        let keep_obs = (cur.obs_enabled, cur.obs_port);
        // 实况窗外观（ADR-0236）同样只由 save_live_appearance 维护
        let keep_live_appearance = cur.live_appearance.clone();
        *cur = config;
        cur.pet_pos = keep.0;
        cur.hud_pos = keep.1;
        cur.hud_info_pos = keep.2;
        cur.hud_info_size = keep.3;
        cur.hud_run = keep.4;
        cur.act3_stage_calibrations = keep.5;
        cur.chess_bonus = keep.6;
        cur.live_width = keep.7;
        cur.live_cards = keep.8;
        cur.hotkeys = keep.9;
        cur.obs_enabled = keep_obs.0;
        cur.obs_port = keep_obs.1;
        cur.live_appearance = keep_live_appearance;
        cur.save(&path)?;
    }
    Ok(())
}

/// 本局记录板：只写 `hud_run` 一个字段，写完广播整份（两个窗口都要跟着）。
#[tauri::command]
fn save_hud_run(
    app: tauri::AppHandle,
    state: tauri::State<AppState>,
    run: serde_json::Value,
) -> Result<(), String> {
    let path = state.config_path.clone();
    let mut cfg = state.config.lock().unwrap();
    cfg.hud_run = run.clone();
    let saved = cfg.save(&path);
    drop(cfg);
    let _ = app.emit("hud-run", run);
    saved
}

#[tauri::command]
fn hud_run_snapshot(state: tauri::State<AppState>) -> serde_json::Value {
    state.config.lock().unwrap().hud_run.clone()
}

/// 实机战场标定：同样只补一个字段。
#[tauri::command]
fn save_stage_calibrations(
    state: tauri::State<AppState>,
    calibrations: serde_json::Value,
) -> Result<(), String> {
    let path = state.config_path.clone();
    let mut cfg = state.config.lock().unwrap();
    cfg.act3_stage_calibrations = calibrations;
    cfg.save(&path)
}


/// 棋子图鉴：每个干员的额外加成档位（`{ "<charId>": 0..3 }`），只补一个字段并广播。
#[tauri::command]
fn save_chess_bonus(
    app: tauri::AppHandle,
    state: tauri::State<AppState>,
    bonus: serde_json::Value,
) -> Result<(), String> {
    let path = state.config_path.clone();
    let mut cfg = state.config.lock().unwrap();
    cfg.chess_bonus = bonus.clone();
    let saved = cfg.save(&path);
    drop(cfg);
    let _ = app.emit("chess-bonus", bonus);
    saved
}

/// 棋子图鉴：按玩家 box 的真实养成算默认档位（`charId → 0..3`）。
///
/// 只读游戏内存：`PlayerData.m_charIdInstMap@0x30` 的每个 `PlayerCharacter` 取
/// `level@0x20` / `evolvePhase@0x28`，按 `evolvePhase*1000 + level` 落到四行表。
#[tauri::command]
fn player_chess_tiers() -> Result<std::collections::BTreeMap<String, i32>, String> {
    memrounds::read_player_chess_tiers()
}

/// 实况窗卡片布局（ADR-0143）：`{ width, cards }` 一次写两个字段，落盘 + 广播 + **重摆窗口**。
///
/// 宽度不是 CSS 而是窗口尺寸（卡片随窗口铺满），所以写完必须让 `hud.rs` 按新宽度重新
/// 摆一次；两个窗口都靠 `live-layout` 同步一份配置副本。
#[tauri::command]
fn save_live_layout(
    app: tauri::AppHandle,
    state: tauri::State<AppState>,
    layout: serde_json::Value,
) -> Result<(), String> {
    let path = state.config_path.clone();
    let mut cfg = state.config.lock().unwrap();
    if let Some(w) = layout.get("width") {
        cfg.live_width = w.clone();
    }
    if let Some(c) = layout.get("cards") {
        cfg.live_cards = c.clone();
    }
    let saved = cfg.save(&path);
    drop(cfg);
    let _ = app.emit("live-layout", layout);
    hud::apply_live_width(&app);
    saved
}

/// 实况窗外观（ADR-0236）：四级字号 / 文字透明度 + 卡片底色 / 不透明度 / 显示方式 /
/// 密度。落盘 + 广播 `live-appearance`，两个窗口各自的 config 副本一起跟上；不改窗口尺寸。
#[tauri::command]
fn save_live_appearance(
    app: tauri::AppHandle,
    state: tauri::State<AppState>,
    appearance: serde_json::Value,
) -> Result<(), String> {
    let path = state.config_path.clone();
    let mut cfg = state.config.lock().unwrap();
    cfg.live_appearance = appearance.clone();
    let saved = cfg.save(&path);
    drop(cfg);
    let _ = app.emit("live-appearance", appearance);
    saved
}

/// 全局热键（ADR-0144）：落盘 + 叫醒热键线程重新登记。
///
/// `WM_HOTKEY` 只投给注册它的那个线程，所以登记只发生在 `hud.rs` 的热键线程里；
/// 这里改完配置投一条线程消息，登记结果由那个线程广播 `hotkey-state`。
#[tauri::command]
fn hud_set_hotkeys(
    app: tauri::AppHandle,
    state: tauri::State<AppState>,
    hotkeys: serde_json::Value,
) -> Result<(), String> {
    let path = state.config_path.clone();
    let mut cfg = state.config.lock().unwrap();
    cfg.hotkeys = hotkeys.clone();
    let saved = cfg.save(&path);
    drop(cfg);
    let _ = app.emit("hotkeys", hotkeys);
    hud::rearm_hotkeys(&app);
    saved
}

/// 两条热键各自登记上了没有（设置页据此写「被占用」）。
#[tauri::command]
fn hotkey_state() -> serde_json::Value {
    let (toggle, shot) = hud::hotkey_flags();
    serde_json::json!({ "toggle": toggle, "shot": shot })
}

// ---- 两条输入线（正常运行由 netsniff::spawn_auto 编排，这些命令只留给排查）----

#[tauri::command]
fn rounds_start(app: tauri::AppHandle, force: Option<bool>) -> memrounds::Snapshot {
    memrounds::start(app, force.unwrap_or(false));
    memrounds::snapshot_now()
}

#[tauri::command]
fn rounds_stop() -> memrounds::Snapshot {
    memrounds::stop();
    memrounds::snapshot_now()
}

#[tauri::command]
fn rounds_state() -> memrounds::Snapshot {
    memrounds::snapshot_now()
}

#[tauri::command]
fn net_start() -> netsniff::NetState {
    netsniff::start();
    netsniff::state()
}

#[tauri::command]
fn net_stop() -> netsniff::NetState {
    netsniff::stop();
    netsniff::state()
}

#[tauri::command]
fn net_state() -> netsniff::NetState {
    netsniff::state()
}

/// 相机机位档位（准备阶段分「商店开 / 关」用；`None` = 还没定位到相机）。
///
/// **特意做成命令而不是快照字段**（ADR-0082 §3）：快照只有内存扫描在跑时才更新，而单人局
/// 没有 `300`、扫描根本不开 —— 字段写法在单人局永远拿不到值。相机探针是独立线程，随时可问。
#[tauri::command]
fn camera_position_type() -> Option<i32> {
    memrounds::camera_position_type()
}

/// 相机位置（世界坐标 `x, y, z`）；`None` = 还没定位到相机。ADR-0086
///
/// 位姿比档位通用：档位是「这张地图自己的选项下标」，位姿在世界坐标里、同一张图同一相位固定，
/// 所以前端可以「教一次、记住」——按最近位姿自动认相位。
#[tauri::command]
fn camera_pose() -> Option<[f32; 3]> {
    memrounds::camera_pose()
}

/// 上面两个读数**有多旧**（毫秒）；`None` = 还没读到过。ADR-0125
///
/// 探针丢掉缓存地址时会做一次全量扫堆（实测 16.5 s），这期间档位与位姿都停在上一拍 ——
/// 不带年龄的读数分不出「没变」和「没读」，2026-12-08 04:12 那两张截图就是这么读错的。
#[tauri::command]
fn camera_age() -> Option<u64> {
    memrounds::camera_age_ms()
}

/// 解析投影的输入（ADR-0199 唯一路径 / ADR-0194 场地根候选）：位姿 + 当前档 + 每档机位表 +
/// 游戏客户区尺寸。
///
/// `options` 是整张表（`[posType, [x, y, z, size]]`）：前端按「同一视角家族的四个锚点」算
/// 场地根的候选位移，靠它决定棋盘被摆在哪个世界位置。
#[tauri::command]
fn camera_projection_state() -> Option<serde_json::Value> {
    let st = memrounds::camera_projection_state()?;
    let client = crate::overlay::game_window().map(|(r, _)| serde_json::json!([r.2, r.3]));
    Some(serde_json::json!({
        "pos": st.pos,
        "quat": st.quat,
        "fov": st.fov,
        "posType": st.pos_type,
        "option": st.option,
        "options": st.options,
        "client": client,
    }))
}

#[tauri::command]
fn enemy_stats_start(app: tauri::AppHandle) -> memrounds::Snapshot {
    #[cfg(debug_assertions)]
    memrounds::enemy_stats_start(app);
    #[cfg(not(debug_assertions))]
    let _ = app;
    memrounds::snapshot_now()
}

#[tauri::command]
fn enemy_stats_stop(app: tauri::AppHandle) -> memrounds::Snapshot {
    #[cfg(debug_assertions)]
    {
        memrounds::enemy_stats_stop();
        memrounds::publish_now(&app);
    }
    #[cfg(not(debug_assertions))]
    let _ = app;
    memrounds::snapshot_now()
}

#[tauri::command]
fn dump_live_check() -> String {
    memrounds::dump_live_check()
}

#[tauri::command]
fn dump_data_center() -> String {
    memrounds::dump_data_center()
}

#[tauri::command]
fn dump_rt_players() -> String {
    memrounds::dump_rt_players()
}

/// 盟约层数探针（ADR-0047 §3.3）：服务端那份每人 `bonds` 的 `stackCnt` 才是**层数**，
/// 客户端 `GarrisonBond` 只有人数。整局每拍攒着，前端「内存转储」块里点一下就摊出来。
#[tauri::command]
fn prep_bonds_probe() -> memrounds::PrepBondProbe {
    memrounds::prep_bonds_probe()
}

// ---- 退出 ----

#[tauri::command]
fn exit_app(app: tauri::AppHandle, reason: Option<String>) {
    log_line(&app, &format!("exit_app: {}", reason.unwrap_or_else(|| "unknown".into())));
    app.exit(0);
}

/// 记录板的 ✕：**退出进程**（用户 2026-11-29 的决定，见 `docs/research/卫戍HUD_架构与边界.md` §5）。
#[tauri::command]
fn close_hud(app: tauri::AppHandle) {
    log_line(&app, "记录板 ✕ → 退出 HUD");
    app.exit(0);
}

/// 启动闸：没有管理员权限就**记一行日志然后退出**（ADR-0182）。
///
/// 清单里是 `requireAdministrator`，正常双击由 Windows 弹 UAC —— 拒绝 UAC 时进程压根不会起来，
/// 走不到这里。这一层只兜「清单没生效 / 被别的启动器剥掉」那种角落：那种情况下 HUD 一行数据
/// 都读不到（内存、raw socket、防火墙规则全部要管理员），留一个空窗口只会让人以为工具坏了。
pub fn require_admin_or_exit() {
    #[cfg(target_os = "windows")]
    {
        if win::is_elevated() {
            return;
        }
        log_boot("启动失败：本进程没有管理员权限 → 退出（清单是 requireAdministrator，正常启动不会走到这里）");
        std::process::exit(1);
    }
}

// ---- 诊断导出（ADR-0184）----

/// 数据目录（`%APPDATA%\com.arknights.strongholdhud`）：日志 / 配置 / 战绩 / 采样都在这。
fn data_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("建不了数据目录：{e}"))?;
    Ok(dir)
}

/// 在资源管理器里打开一个目录（打不开只影响体验，不算功能失败）。
fn reveal_dir(path: &std::path::Path) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg(path)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("打不开资源管理器：{e}"))
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = path;
        Err("只有 Windows 能打开资源管理器".to_string())
    }
}

/// 现在是不是管理员（只进诊断包，不进自检：能看见面板的进程一定已提权，ADR-0182）。
fn admin_now() -> bool {
    #[cfg(target_os = "windows")]
    {
        win::is_elevated()
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

fn epoch_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// 诊断目录名的时间戳：前端给 `YYYY-MM-DD-HH-MM-SS`（本地时间），只留安全字符；
/// 没给或太短就退回 epoch 秒（没有日期库，不在这里自己算历法）。
fn pick_stamp(meta: &serde_json::Value) -> String {
    let cleaned: String = meta
        .get("stamp")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(32)
        .collect();
    if cleaned.len() >= 8 {
        cleaned
    } else {
        epoch_secs().to_string()
    }
}

/// 「打开数据目录」：自检面板那颗按钮 —— 用户报问题时最常要做的事（ADR-0184）。
#[tauri::command]
fn open_data_dir(app: tauri::AppHandle) -> Result<String, String> {
    let dir = data_dir(&app)?;
    reveal_dir(&dir)?;
    Ok(dir.to_string_lossy().into_owned())
}

/// 诊断包最多留几份（每份最多约 24 MB 日志，不清理会越堆越多）。
const DIAG_KEEP: usize = 3;

/// 只留最近 `keep` 份诊断包（按 mtime 排，新的在前）。
fn prune_diagnostics(root: &std::path::Path, keep: usize) {
    let Ok(rd) = std::fs::read_dir(root) else { return };
    let mut dirs: Vec<(std::time::SystemTime, std::path::PathBuf)> = rd
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_dir())
        .filter_map(|e| {
            let at = e.metadata().ok()?.modified().ok()?;
            Some((at, e.path()))
        })
        .collect();
    if dirs.len() <= keep {
        return;
    }
    dirs.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, path) in dirs.into_iter().skip(keep) {
        let _ = std::fs::remove_dir_all(path);
    }
}

/// 导出一份诊断包：`app.log`（含滚过的几份）+ `summary.json`，落
/// `<数据目录>\diagnostics\diag-<时间戳>\`，导完在资源管理器里打开。
///
/// **不打包 `matches\`**（对局记录）：那是用户的战绩、体积也大；要查记录问题单独给文件。
/// `meta` 由前端附上小对象（数据包 manifest 版本这类），别塞实时快照。
#[tauri::command]
fn export_diagnostics(app: tauri::AppHandle, meta: serde_json::Value) -> Result<String, String> {
    let base = data_dir(&app)?;
    let root = base.join("diagnostics");
    let dir = root.join(format!("diag-{}", pick_stamp(&meta)));
    std::fs::create_dir_all(&dir).map_err(|e| format!("建不了诊断目录：{e}"))?;
    let mut logs: Vec<String> = Vec::new();
    let names = std::iter::once(LOG_FILE.to_string())
        .chain((1..=LOG_KEEP).map(|i| format!("{LOG_FILE}.{i}")));
    for name in names {
        let src = base.join(&name);
        if src.is_file() && std::fs::copy(&src, dir.join(&name)).is_ok() {
            logs.push(name);
        }
    }
    let summary = serde_json::json!({
        "appVersion": env!("CARGO_PKG_VERSION"),
        "admin": admin_now(),
        "contract": memrounds::build_check(),
        "selfCheck": self_check(app.clone()),
        "logs": logs,
        "meta": meta,
    });
    let text = serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("summary.json"), text).map_err(|e| format!("写 summary.json 失败：{e}"))?;
    let path = dir.to_string_lossy().into_owned();
    log_line(&app, &format!("导出诊断：{path}（日志 {logs:?}）"));
    // 只留最近几份：一份最多约 24 MB，用户多点几次就会堆成几百 MB
    prune_diagnostics(&root, DIAG_KEEP);
    // 打开失败不影响导出结果：路径已经返回给前端了
    let _ = reveal_dir(&dir);
    Ok(path)
}

// ---- WebView2 运行时闸（ADR-0186）----
//
// 三个窗口都是 WebView2 建的。运行时缺失时 `tauri::Builder::build()` 直接失败、我们的
// `.expect` 会 panic，而 release 版 `windows_subsystem = "windows"` 把 panic 输出吞掉 ——
// 用户看到的是「双击 → 弹 UAC → 什么都没有」。这条闸把它换成一句人话 + 退出码 1。

/// WebView2 Runtime 的客户端 GUID（与 NSIS 脚本里那条存在性检查同一个键）。
#[cfg(target_os = "windows")]
const WEBVIEW2_CLIENT_GUID: &str = "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";

#[cfg(target_os = "windows")]
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 读一个 `REG_SZ`（键不存在 / 值是空串都算「没有」）。
#[cfg(target_os = "windows")]
fn reg_sz(
    hkey: windows_sys::Win32::System::Registry::HKEY,
    subkey: &str,
    value: &str,
) -> Option<String> {
    use windows_sys::Win32::System::Registry::{RegGetValueW, RRF_RT_REG_SZ};
    let key = wide(subkey);
    let name = wide(value);
    let mut buf = [0u16; 128];
    let mut size = (buf.len() * 2) as u32;
    let rc = unsafe {
        RegGetValueW(
            hkey,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr() as *mut std::ffi::c_void,
            &mut size,
        )
    };
    if rc != 0 {
        return None;
    }
    let len = (size as usize / 2).saturating_sub(1).min(buf.len());
    let text = String::from_utf16_lossy(&buf[..len]);
    (!text.is_empty()).then_some(text)
}

/// 判定（纯函数）：注册表三处任一有值，或文件系统里找到一份，就算装了。
fn webview2_present(registry: &[Option<String>], on_disk: bool) -> bool {
    on_disk
        || registry
            .iter()
            .any(|v| v.as_deref().is_some_and(|s| !s.is_empty()))
}

/// 文件系统兜底：注册表被清过但文件还在（固定运行时 / 绿色安装）。
#[cfg(target_os = "windows")]
fn webview2_on_disk() -> Option<String> {
    let mut roots: Vec<std::path::PathBuf> = Vec::new();
    for var in ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"] {
        if let Ok(p) = std::env::var(var) {
            roots.push(std::path::PathBuf::from(p));
        }
    }
    // 布局：`<root>\Microsoft\EdgeWebView\Application\<版本>\msedgewebview2.exe`
    for root in roots {
        let app = root.join("Microsoft").join("EdgeWebView").join("Application");
        let Ok(entries) = std::fs::read_dir(&app) else { continue };
        for entry in entries.flatten() {
            let dir = entry.path();
            if dir.join("msedgewebview2.exe").is_file() {
                return Some(
                    dir.file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "?".into()),
                );
            }
        }
    }
    None
}

/// 本机 WebView2 运行时的版本（`None` = 没装）。
///
/// 注册表三条的顺序与 NSIS 安装器一致（x64 机器先读 `WOW6432Node`）：安装器怎么判「装没装」，
/// 这里就怎么判 —— 两处口径一致，才不会出现「安装器说装过了、启动又说没有」。
#[cfg(target_os = "windows")]
fn webview2_version() -> Option<String> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    let keys = [
        (HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients"),
        (HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\EdgeUpdate\Clients"),
        (HKEY_CURRENT_USER, r"SOFTWARE\Microsoft\EdgeUpdate\Clients"),
    ];
    let mut found: Vec<Option<String>> = Vec::with_capacity(3);
    for (root, sub) in keys {
        found.push(reg_sz(root, &format!("{sub}\\{WEBVIEW2_CLIENT_GUID}"), "pv"));
    }
    let on_disk = webview2_on_disk();
    if !webview2_present(&found, on_disk.is_some()) {
        return None;
    }
    found.into_iter().flatten().next().or(on_disk)
}

/// 一句人话的致命提示（还没有 Tauri、没有窗口，只有 Win32 MessageBox）。
#[cfg(target_os = "windows")]
fn show_fatal_message(text: &str, caption: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        MessageBoxW, MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MB_TOPMOST,
    };
    let body = wide(text);
    let title = wide(caption);
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            body.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONERROR | MB_SETFOREGROUND | MB_TOPMOST,
        );
    }
}

/// 启动闸（二）：没有 WebView2 运行时 → 提示一句再以退出码 1 退出（ADR-0186）。
pub fn require_webview2_or_exit() {
    #[cfg(target_os = "windows")]
    {
        if webview2_version().is_some() {
            return;
        }
        log_boot("启动失败：本机没有 WebView2 运行时（一个窗口都建不出来）→ 提示后退出");
        show_fatal_message(
            "缺少 Microsoft Edge WebView2 运行时，界面无法创建。\n\n\
             用 HUD 的安装包安装会自动补上它；直接运行 exe 时，需要本机已经装着这个运行时。",
            "卫戍 HUD · 缺少运行时",
        );
        std::process::exit(1);
    }
}

/// 自检（阶段 4）：一次回答「为什么没数据」 —— 抓包 / 热键 / 数据包 / 窗口 / 前台。
///
/// 这些事实分散在三处（进程完整性、子进程、netsniff 的 stats 文件），前端拿不到，
/// 所以由 Rust 汇总成一份 JSON 给界面上那个「ⓘ 自检」面板。
///
/// **提权不再进来**（ADR-0182）：清单是 `requireAdministrator`、启动闸在 `main.rs`，
/// 能跑到这里的进程一定是提权的 —— 一栏永远写「已提权」只是噪音（ADR-0063）。
#[tauri::command]
fn self_check(app: tauri::AppHandle) -> serde_json::Value {
    #[cfg(target_os = "windows")]
    let foreground_fullscreen = win::foreground_fullscreen_excluding(std::process::id());
    #[cfg(not(target_os = "windows"))]
    let foreground_fullscreen = false;
    serde_json::json!({
        "appVersion": env!("CARGO_PKG_VERSION"),
        // 构建指纹（ADR-0202）：这个 exe 是哪个 commit、哪天编的（本地构建 = 本机 sha 或 `local`）
        "build": {
            "commit": env!("SPH_BUILD_COMMIT"),
            "time": env!("SPH_BUILD_TIME"),
        },
        // 本机客户端与契约的比对（ADR-0183）：不一致时内存读取会被拦下，这里给出原因
        "gameBuild": memrounds::build_check(),
        // 数据包与当前对局的赛季对不对得上（ADR-0187）：不同季时跨赛季会重排的表只写 id
        "season": memrounds::season_check(),
        // WebView2 运行时版本（ADR-0186）：渲染类问题先看这一格
        "webview2": webview2_version(),
        "net": netsniff::stats(),
        "netRunning": netsniff::running(),
        // 抓包在跑、上行也攒了，却一个下行都收不到 —— 多半是防火墙没放行（ADR-0171）
        "netInboundBlocked": netsniff::inbound_blocked(),
        "hotkeyToggle": hud::hotkey_ok(),
        // 前台是不是「铺满显示器、且不是我们」的窗口：独占全屏会盖住 HUD（已知边界）
        "foregroundFullscreen": foreground_fullscreen,
        "visible": win_of(&app, hud::HUD_LABEL)
            .and_then(|w| w.is_visible().ok())
            .unwrap_or(false),
        // 两窗各自的可见性与实况窗的自动隐藏条件（ADR-0099）
        "infoVisible": hud::info_visible(&app),
        "liveWanted": hud::live_wanted(),
        "gameRunning": hud::game_running(),
        "gameForeground": hud::game_foreground(),
        "selfForeground": hud::self_foreground(),
        "selfFromGame": hud::self_from_game(),
        "trayOk": hud::tray_ok(),
    })
}

// ---- 开发期的 WebView2 远程调试口（默认关，只有设了环境变量才开）----
//
// 实机体检脚本 `scripts/dev_smoke.mjs` 靠 CDP 在页面里跑 `invoke`，所以 HUD 也要能开口。
// 面板用的环境变量是 `ARKNIGHTS_WEBVIEW_DEBUG_PORT`，这里换一个前缀，
// 两个 app 同时开着时不会互相抢 9222。
//
// **发行版也认这个变量**（ADR-0189）：发版后要对**装出来的那个 exe** 跑一次同样的冒烟，
// 而 debug 构建的 exe 与发行版不是同一个东西（嵌入资源 / 优化 / 清单都一样，但代码路径不同）。
// 不设变量时下面整段不会执行 —— 端口只有显式设了才开，且监听在本机回环上。
const ENV_DEVTOOLS_PORT: &str = "SPH_WEBVIEW_DEBUG_PORT";
const WRY_DEFAULT_BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --autoplay-policy=no-user-gesture-required";

fn inject_devtools_port(context: &mut tauri::Context<tauri::Wry>) {
    let port = std::env::var(ENV_DEVTOOLS_PORT)
        .ok()
        .and_then(|v| v.trim().parse::<u16>().ok())
        .filter(|p| *p != 0);
    let Some(port) = port else { return };
    let extra = format!("--remote-debugging-port={port}");
    let mut injected = 0usize;
    for w in &mut context.config_mut().app.windows {
        let args = w.additional_browser_args.get_or_insert_with(String::new);
        if args.contains(&extra) {
            continue;
        }
        if !args.is_empty() {
            args.push(' ');
        }
        args.push_str(WRY_DEFAULT_BROWSER_ARGS);
        args.push(' ');
        args.push_str(&extra);
        injected += 1;
    }
    log_boot(&format!(
        "已给 {injected} 个窗口注入 WebView2 远程调试口 :{port}（{ENV_DEVTOOLS_PORT}）"
    ));
}
/// 有没有**同模式**的实例在跑（心跳新鲜 + pid 真的还活着）。
fn live_instance_now(paths: &instance::Paths) -> Option<u32> {
    let pid = instance::live_instance(paths)?;
    if !win::pid_alive(pid) {
        log_boot(&format!(
            "启动判定：心跳声称 pid={pid} 在跑，但进程已经不在了 → 当作没有实例（清掉过期心跳）"
        ));
        instance::clear_heartbeat(paths);
        return None;
    }
    Some(pid)
}

/// 启动判定（`main.rs` 在进 Tauri 之前调一次）：已有实例就请它把记录板带到前台，本进程退出。
///
/// 为什么必须在建窗之前判：HUD 一进 `setup` 就会起抓包与内存扫描，两个实例同时跑
/// 等于两份引擎、两份 Python、还会互抢全局热键（2026-11-29 实机踩过）。
pub fn boot_plan() -> bool {
    let Some(paths) = instance::paths() else {
        log_boot("启动判定：拿不到 %APPDATA%，按「没有实例」处理，直接进 run()");
        return false;
    };
    let me = std::process::id();
    if let Some(pid) = live_instance_now(&paths) {
        let ok = instance::request_wake(&paths, me);
        log_boot(&format!(
            "启动判定：已有实例在运行（pid={pid}）→ {}，本进程退出",
            if ok { "已请求它把记录板带到前台" } else { "唤醒请求写入失败（目录不可写？）" }
        ));
        return true;
    }
    // 上一次没人消费的唤醒请求不能让新实例一上来就弹自己
    instance::clear_wake(&paths);
    log_boot(&format!("启动判定：没有其它实例（pid={me}），进 run()"));
    false
}

/// 每 2 s 写一次心跳（独立线程，不经过主线程）。
fn start_instance_heartbeat() {
    std::thread::spawn(move || {
        let Some(paths) = instance::paths() else { return };
        let me = std::process::id();
        loop {
            instance::write_heartbeat(&paths, me);
            std::thread::sleep(std::time::Duration::from_millis(instance::HEARTBEAT_INTERVAL_MS));
        }
    });
}

/// 轮询唤醒请求：第二次双击 exe 时，把已经在跑的记录板重新带到前台。
fn start_wake_watch(app: tauri::AppHandle) {
    std::thread::spawn(move || {
        let Some(paths) = instance::paths() else { return };
        loop {
            if let Some(pid) = instance::take_wake(&paths, instance::MODE) {
                log_line(&app, &format!("收到唤醒请求（发起 pid={pid}）：把记录板带到前台"));
                hud::wake(&app);
            }
            std::thread::sleep(std::time::Duration::from_millis(instance::WAKE_POLL_MS));
        }
    });
}
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let mut context = tauri::generate_context!();
    inject_devtools_port(&mut context);
    let app = tauri::Builder::default()
        .on_window_event(|window, event| {
            // 拖动 / 缩放停手后防抖落盘：实况窗记位置，信息窗记位置与尺寸（ADR-0091 §5）
            match event {
                tauri::WindowEvent::Moved(pos) => {
                    if window.label() == hud::HUD_LABEL {
                        hud::note_moved(window.app_handle(), pos.x, pos.y);
                    } else if window.label() == hud::INFO_LABEL {
                        hud::note_info_moved(window.app_handle(), pos.x, pos.y);
                    }
                }
                tauri::WindowEvent::Resized(size) => {
                    if window.label() == hud::INFO_LABEL {
                        hud::note_info_resized(window.app_handle(), size.width, size.height);
                    }
                }
                _ => {}
            }
        })
        .setup(|app| {
            let config_path = app.path().app_data_dir()?.join("config.json");
            let mut config = Config::load(&config_path);
            // 首次运行：把面板那份配置里的「这一局 / 布局 / 位置 / 标定」导过来，
            // 否则老用户升级后记录板与本局记录全空（数据没丢，只是还在旧目录里）。
            migrate_from_panel(&config_path, &mut config);
            log_line(app.handle(), &format!("--- HUD started pid={}", std::process::id()));
            // 旧对局记录一次性改成 gzip（ADR-0234）：只迁能回读验证的，失败的原样留着。
            if let Ok(dir) = app.path().app_data_dir().map(|d| d.join("matches")) {
                let (ok, failed) = history::compact_legacy_matches(&dir);
                if ok > 0 || failed > 0 {
                    log_line(
                        app.handle(),
                        &format!("[history] 旧对局记录 gzip 迁移：成功 {ok} 份，失败 {failed} 份"),
                    );
                }
            }

            app.manage(AppState {
                config: Mutex::new(config),
                config_path,
            });
            // OBS 浏览器源（ADR-0226）：只监听 127.0.0.1；默认关闭，启用才起监听
            app.manage(obs::ObsManager::default());
            obs::apply(app.handle());

            // 网络旁路：app 一起来就抓（`300` 一局只发一次，不能等窗口）
            netsniff::start();
            // 自动编排：抓到新对局的 `300` → 开内存扫描；对局结束 → 停（ADR-0060）
            netsniff::spawn_auto(app.handle().clone());
            // 相机档位（覆盖层按相位挑机位单应用）：独立线程，**不依赖** `300` 触发的内存扫描
            // —— 单人局没有 `300`、HUD 中途启动时扫描也不会跑（ADR-0082）
            memrounds::spawn_camera_probe(app.handle().clone());
            // 敌人四维：只在 debug 构建自动采（写 `%APPDATA%\...\enemy-stats\match-<seed>.jsonl`
            // 供对表）；release 不建线程、不读、不写（ADR-0243）。
            #[cfg(debug_assertions)]
            memrounds::enemy_stats_start(app.handle().clone());
            // 两个记录板家族窗口的显示 / 隐藏 / 高度 / 位置尺寸落盘线程 / 全局热键（ADR-0091）
            hud::setup(app.handle());
            hud::start(app.handle().clone());
            // 实况窗「游戏不在前台自动隐藏」：前台轮询（ADR-0099）。先起它再 open_hud，
            // 否则启动那一瞬间还读不到「游戏在不在前台」，实况窗会晚一拍才出现。
            hud::start_foreground_watch(app.handle().clone());
            // 托盘：两个窗口都能藏，它是藏起来之后唯一的可见锚点（ADR-0099）
            tray::setup(app.handle());
            // 游戏画面上的路线覆盖层（ADR-0071）：建窗就藏好，跟随游戏窗口几何
            overlay::setup(app.handle());
            overlay::start_watch(app.handle().clone());
            // 单实例：写心跳 + 轮询唤醒（第二次双击 exe 时把记录板带到前台）
            start_instance_heartbeat();
            start_wake_watch(app.handle().clone());

            // 独立 app 没有「桌宠唤醒」：起来就把记录板摆出来
            if let Err(e) = hud::open_hud(app.handle().clone()) {
                log_line(app.handle(), &format!("启动时显示记录板失败：{e}"));
            }
            log_line(app.handle(), "setup 完成");
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_config,
            save_config,
            // OBS 浏览器源（ADR-0226）：只读直播源的开关 / 端口
            obs::obs_status,
            obs::obs_set,
            save_hud_run,
            hud_run_snapshot,
            save_stage_calibrations,
            save_chess_bonus,
            player_chess_tiers,
            save_live_layout,
            save_live_appearance,
            hud_set_hotkeys,
            hotkey_state,
            log_mark,
            self_check,
            rounds_start,
            rounds_stop,
            rounds_state,
            net_start,
            net_stop,
            net_state,
            camera_position_type,
            camera_pose,
            camera_age,
            camera_projection_state,
            enemy_stats_start,
            enemy_stats_stop,
            dump_live_check,
            dump_data_center,
            dump_rt_players,
            prep_bonds_probe,
            exit_app,
            close_hud,
            // 诊断（ADR-0184）：打开数据目录 / 导出一份诊断包
            open_data_dir,
            export_diagnostics,
            hud::open_hud,
            hud::resize_hud,
            hud::hud_state,
            // 两窗各自的显示 / 隐藏（ADR-0099）：`hud` 开关 = 实况窗意图，另一个 = 最小化到托盘
            hud::hud_set_live,
            hud::hud_hide_info,
            hud::hud_drag,
            hud::hud_drag_end,
            // 游戏画面路线覆盖层（ADR-0071）
            overlay::show_route_overlay,
            overlay::hide_route_overlay,
            shot::overlay_shot,
            overlay::route_overlay_state,
            overlay::route_overlay_rect,
            // 对局历史（ADR-0065）：读 matches/ 下已经落盘的每一局
            history::history_list,
            history::history_get,
            history::history_delete,
            history::history_reveal,
        ])
        .build(context)
        .expect("error while building tauri application");
    app.run(|handle, event| {
        // 正常退出时删心跳：否则「退出后 6 秒内再点 exe」会被当成「已有实例在跑」，
        // 用户点了却什么都没发生（进程被杀的情况删不掉，判定方还有 `win::pid_alive` 兜底）。
        if let tauri::RunEvent::Exit = event {
            if let Some(paths) = instance::paths() {
                instance::clear_heartbeat(&paths);
            }
            log_line(handle, "RunEvent::Exit（已清掉心跳）");
        }
    });
}

#[cfg(test)]
mod webview2_gate_tests {
    use super::webview2_present;

    /// 注册表三处任一处有版本号就算装了（x64 / 32 位 / 用户级，与安装器同口径）
    #[test]
    fn 注册表任一有值就算装了() {
        assert!(webview2_present(&[Some("120.0".into()), None, None], false));
        assert!(webview2_present(&[None, None, Some("120.0".into())], false));
    }

    /// 注册表被清过但文件还在（固定运行时 / 绿色安装）：算装了
    #[test]
    fn 文件系统兜底也算装了() {
        assert!(webview2_present(&[None, None, None], true));
    }

    /// 都没有才算没装；注册表里「存在但值为空」也当没有
    #[test]
    fn 都没有才算没装() {
        assert!(!webview2_present(&[None, None, None], false));
        assert!(!webview2_present(&[Some(String::new())], false));
    }
}

#[cfg(test)]
mod log_rotate_tests {
    use super::{rotate_logs, rotate_needed, LOG_MAX_BYTES};

    /// 到上限不滚、超一点就滚（「超过」不是「达到」）
    #[test]
    fn 上限是超过才滚() {
        assert!(!rotate_needed(0));
        assert!(!rotate_needed(LOG_MAX_BYTES));
        assert!(rotate_needed(LOG_MAX_BYTES + 1));
    }

    /// 链路：`app.log` → `.1` → `.2`，`.2` 之前的丢掉（不会越滚越多）
    #[test]
    fn 滚完是两条链() {
        let dir = std::env::temp_dir().join(format!("sph-log-rotate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("app.log"), "now").unwrap();
        std::fs::write(dir.join("app.log.1"), "prev").unwrap();
        std::fs::write(dir.join("app.log.2"), "older").unwrap();

        rotate_logs(&dir);

        assert_eq!(std::fs::read_to_string(dir.join("app.log.1")).unwrap(), "now");
        assert_eq!(std::fs::read_to_string(dir.join("app.log.2")).unwrap(), "prev");
        // 三份之外的产物不存在（`.3` 不该出现），原来的 app.log 已被挪走
        assert!(!dir.join("app.log").exists());
        assert!(!dir.join("app.log.3").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
