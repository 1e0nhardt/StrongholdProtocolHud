//! OBS 浏览器源（ADR-0226）：
//!
//! 一个**只监听 `127.0.0.1`** 的只读 HTTP 服务，给 OBS 的「浏览器源」提供：
//!   · `/`            → `obs.html`（独立入口，复用桌面实况窗的六张卡 + 趣味数据）
//!   · `/api/state`   → 当前直播快照（JSON）
//!   · `/api/events`  → SSE（状态变了才推 + 心跳；连上先推当前快照）
//!   · 其余 GET       → `AssetResolver` 里打包好的前端资源（`data/` 等数据包不另复制）
//!
//! 这里只往下发**筛过的直播快照**：未来回合、隐藏首领（R15 前）、seed / addr /
//! 诊断字段、别人的昵称都不出这个口子。没有写接口；页面不能改配置、不能控制 HUD。
//!
//! 服务由 `ObsManager` 管理：设置页的 `obs_set` 落盘后立即启停；换端口会先关旧监听再绑新的。
//! 默认关闭；`apply` 在 setup 里按配置调用，不主动碰游戏。

use std::collections::{HashMap, HashSet};
use std::convert::Infallible;
use std::net::Ipv4Addr;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use hyper::body::{Body, Frame, Incoming, SizeHint};
use hyper::header::{CACHE_CONTROL, CONTENT_TYPE, HOST};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use serde::Serialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};
use tokio::net::TcpListener;
use tokio::sync::{broadcast, mpsc, watch};

use crate::config::{obs_port_ok, Config, OBS_PORT_DEFAULT};
use crate::{history, memrounds, netsniff, AppState};

/// 单份对局记录的上限（与 history 同一口径；只取 `records.itemUses`，大了就不读）。
const MAX_MATCH_BYTES: u64 = 64 * 1024 * 1024;
/// 快照刷新节奏（毫秒）。实况数据的推送到前端本身也是 500 ms 左右一拍。
const REFRESH_MS: u64 = 500;
/// SSE 心跳间隔（秒）。
const SSE_KEEPALIVE_SECS: u64 = 15;

// ---------------------------------------------------------------------------
// 状态 / 启停
// ---------------------------------------------------------------------------

/// 设置页读的直播源状态（ADR-0226）。
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ObsStatus {
    pub enabled: bool,
    pub port: u16,
    pub running: bool,
    pub error: Option<String>,
    /// 给 OBS 浏览器源填的地址（只显示，不自动打开）
    pub url: String,
}

#[derive(Default)]
pub struct ObsManager {
    ctl: Mutex<Ctl>,
}

#[derive(Default)]
struct Ctl {
    /// 每次启停 / 换端口 +1；旧任务退出时只看自己的 generation，不会改掉新任务的状
    generation: u64,
    running: bool,
    error: Option<String>,
    /// 关掉 / 换端口时给旧任务发 true；老监听退出后端口才会释放
    shutdown: Option<watch::Sender<bool>>,
}

fn effective_port(port: u16) -> u16 {
    if obs_port_ok(port) {
        port
    } else {
        OBS_PORT_DEFAULT
    }
}

/// 设置页看一眼当前状态。`running` 是监听真的绑上了（绑定失败写 `error`）。
pub fn status(app: &AppHandle) -> ObsStatus {
    let (enabled, port) = {
        let st = app.state::<AppState>();
        let c = st.config.lock().unwrap();
        (c.obs_enabled, c.obs_port)
    };
    let port = effective_port(port);
    let manager = app.state::<ObsManager>();
    let ctl = manager.ctl.lock().unwrap();
    ObsStatus {
        enabled,
        port,
        running: ctl.running,
        error: ctl.error.clone(),
        url: format!("http://127.0.0.1:{port}/"),
    }
}

/// 按配置启停（setup 里调一次；`obs_set` 改完配置也走这里）。
pub fn apply(app: &AppHandle) {
    let (enabled, port) = {
        let st = app.state::<AppState>();
        let c = st.config.lock().unwrap();
        (c.obs_enabled, c.obs_port)
    };
    if !enabled {
        stop(app);
        return;
    }
    start(app, effective_port(port));
}

/// 改启用 / 端口：校验端口、落盘、立即启停。失败（端口不合法）不写配置。
pub fn set(app: &AppHandle, enabled: bool, port: u16) -> Result<ObsStatus, String> {
    if !obs_port_ok(port) {
        return Err("端口要在 1024~65535 之间".into());
    }
    {
        let st = app.state::<AppState>();
        let mut c = st.config.lock().unwrap();
        c.obs_enabled = enabled;
        c.obs_port = port;
        c.save(&st.config_path)?;
    }
    apply(app);
    Ok(status(app))
}

fn start(app: &AppHandle, port: u16) {
    let manager = app.state::<ObsManager>();
    let (tx, rx) = watch::channel(false);
    let gen = {
        let mut ctl = manager.ctl.lock().unwrap();
        ctl.generation = ctl.generation.wrapping_add(1);
        let g = ctl.generation;
        if let Some(old) = ctl.shutdown.take() {
            old.send_replace(true);
        }
        ctl.running = false;
        ctl.error = None;
        ctl.shutdown = Some(tx);
        g
    };
    let app2 = app.clone();
    tauri::async_runtime::spawn(async move { run_server(app2, port, gen, rx).await });
}

fn stop(app: &AppHandle) {
    let manager = app.state::<ObsManager>();
    let mut ctl = manager.ctl.lock().unwrap();
    ctl.generation = ctl.generation.wrapping_add(1);
    if let Some(old) = ctl.shutdown.take() {
        old.send_replace(true);
    }
    ctl.running = false;
    ctl.error = None;
}

fn set_status(app: &AppHandle, gen: u64, running: bool, error: Option<String>) {
    let manager = app.state::<ObsManager>();
    let mut ctl = manager.ctl.lock().unwrap();
    // 旧任务退出时（generation 已经变了）不许改新任务的状态
    if ctl.generation == gen {
        ctl.running = running;
        ctl.error = error;
    }
}

// ---------------------------------------------------------------------------
// 服务主循环
// ---------------------------------------------------------------------------

async fn wait_stop(sd: &mut watch::Receiver<bool>) {
    loop {
        if *sd.borrow() {
            return;
        }
        if sd.changed().await.is_err() {
            return;
        }
    }
}

/// 绑端口：旧监听刚关时可能还占着，重试约 1.5 s；中途被停掉就返回 `None`。
async fn bind_retry(
    port: u16,
    sd: &mut watch::Receiver<bool>,
) -> Result<TcpListener, Option<String>> {
    let mut last = None;
    for attempt in 0..15 {
        if *sd.borrow() {
            return Err(None);
        }
        match TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await {
            Ok(l) => return Ok(l),
            Err(e) => {
                last = Some(e.to_string());
                if attempt == 14 {
                    break;
                }
                let mut wait_sd = sd.clone();
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_millis(100)) => {}
                    _ = wait_stop(&mut wait_sd) => return Err(None),
                }
            }
        }
    }
    Err(last)
}

async fn run_server(app: AppHandle, port: u16, gen: u64, mut shutdown: watch::Receiver<bool>) {
    let listener = match bind_retry(port, &mut shutdown).await {
        Ok(l) => l,
        Err(Some(e)) => {
            if !*shutdown.borrow() {
                let msg = format!("端口 {port} 启动失败：{e}");
                crate::log_line(&app, &format!("[obs] {msg}"));
                set_status(&app, gen, false, Some(msg));
            }
            return;
        }
        Err(None) => return,
    };
    set_status(&app, gen, true, None);
    crate::log_line(&app, &format!("[obs] listening http://127.0.0.1:{port}/"));

    let hub = Arc::new(Hub::new(app.clone()));
    // 先算一遍初始快照再开始 accept（/api/state 和 SSE 都要立刻有内容）
    refresh_state(&hub);

    let tick_hub = hub.clone();
    let tick_sd = shutdown.clone();
    let ticker = tokio::spawn(async move { run_tick(tick_hub, tick_sd).await });

    loop {
        tokio::select! {
            _ = wait_stop(&mut shutdown) => break,
            accepted = listener.accept() => {
                match accepted {
                    Ok((stream, _peer)) => {
                        let app = app.clone();
                        let hub2 = hub.clone();
                        tokio::spawn(async move {
                            let svc = service_fn(move |req: Request<Incoming>| {
                                let app = app.clone();
                                let hub = hub2.clone();
                                async move { Ok::<_, Infallible>(handle_request(req, app, hub, port)) }
                            });
                            // 连接被客户端关掉是常态（OBS 刷新 / 页面关闭），不记日志
                            let _ = http1::Builder::new()
                                .serve_connection(TokioIo::new(stream), svc)
                                .await;
                        });
                    }
                    Err(_) => {
                        if *shutdown.borrow() {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                }
            }
        }
    }
    ticker.abort();
    set_status(&app, gen, false, None);
    crate::log_line(&app, "[obs] stopped");
}

async fn run_tick(hub: Arc<Hub>, mut sd: watch::Receiver<bool>) {
    let mut tick = tokio::time::interval(Duration::from_millis(REFRESH_MS));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    tick.tick().await; // 初始快照已经在 accept 前算过，跳过这一拍
    loop {
        tokio::select! {
            _ = wait_stop(&mut sd) => break,
            _ = tick.tick() => {
                let h = hub.clone();
                let _ = tokio::task::spawn_blocking(move || refresh_state(&h)).await;
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 直播快照
// ---------------------------------------------------------------------------

struct Hub {
    app: AppHandle,
    /// 这一次监听进程的标识：页面据此发现「HUD 换了进程、revs 从 0 重来」。
    boot: u64,
    /// 最新完整快照（给 /api/state 和 SSE 的初始帧）
    state: watch::Sender<Arc<String>>,
    /// 变化通知；SSE 连接订阅它
    events: broadcast::Sender<Arc<String>>,
    prev: Mutex<Prev>,
    /// 历史 `records.itemUses` 的按文件缓存（mtime + size 没变就不重读）
    coin: Mutex<HashMap<String, CachedCoin>>,
}

impl Hub {
    fn new(app: AppHandle) -> Self {
        let (state, _) = watch::channel(Arc::new(String::from("{}")));
        let (events, _) = broadcast::channel(8);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let boot = now ^ (std::process::id() as u64).rotate_left(32);
        Self {
            app,
            boot,
            state,
            events,
            prev: Mutex::new(Prev::default()),
            coin: Mutex::new(HashMap::new()),
        }
    }
}

#[derive(Default)]
struct Prev {
    live: String,
    run: String,
    config: String,
    fun: String,
    /// 抓包那一份（DIY 映射 / 悬赏候选）：`net_state` 每 2 s 拉一次，不靠 SSE 派事件，
    /// 但同样按分片 rev 推送
    net: String,
    /// `live / hudRun / config / fun / net` 五个分片的版本；只有变化的那个 +1
    revs: [u64; 5],
}

struct Parts {
    live: String,
    run: String,
    config: String,
    fun: String,
    net: String,
}

/// 重算快照；四个分片有任何一个变了才递增对应 rev 并广播。
fn refresh_state(hub: &Hub) {
    let parts = build_parts(hub);
    let mut prev = hub.prev.lock().unwrap();
    let mut revs = prev.revs;
    let mut changed = false;
    if parts.live != prev.live {
        prev.live = parts.live;
        revs[0] += 1;
        changed = true;
    }
    if parts.run != prev.run {
        prev.run = parts.run;
        revs[1] += 1;
        changed = true;
    }
    if parts.config != prev.config {
        prev.config = parts.config;
        revs[2] += 1;
        changed = true;
    }
    if parts.fun != prev.fun {
        prev.fun = parts.fun;
        revs[3] += 1;
        changed = true;
    }
    if parts.net != prev.net {
        prev.net = parts.net;
        revs[4] += 1;
        changed = true;
    }
    prev.revs = revs;
    if !changed {
        return;
    }
    // 分片已经是合法 JSON 字符串，直接拼进整份状态（不再解析一遍）
    let text = format!(
        "{{\"revs\":{{\"live\":{},\"hudRun\":{},\"config\":{},\"fun\":{},\"net\":{}}},\"boot\":{},\"live\":{},\"hudRun\":{},\"config\":{},\"fun\":{},\"net\":{}}}",
        revs[0], revs[1], revs[2], revs[3], revs[4], hub.boot, prev.live, prev.run, prev.config, prev.fun, prev.net
    );
    let arc = Arc::new(text);
    hub.state.send_replace(arc.clone());
    let _ = hub.events.send(arc);
}

fn build_parts(hub: &Hub) -> Parts {
    let cfg = {
        let st = hub.app.state::<AppState>();
        let c = st.config.lock().unwrap();
        c.clone()
    };
    let hud_round = cfg.hud_run.get("round").and_then(Value::as_i64).unwrap_or(0);

    let snap = memrounds::snapshot_now();
    let status_round = snap.status.as_ref().map(|s| s.round as i64).unwrap_or(0);
    let effective = if status_round > 0 {
        status_round
    } else {
        hud_round
    };
    let live = serde_json::to_value(&snap)
        .map(|v| sanitize_live_value(v, hud_round))
        .unwrap_or(Value::Null);
    let run = sanitize_hud_run_value(cfg.hud_run.clone());
    let config = config_value(&cfg);
    let fun = json!({ "coinSamples": coin_samples(hub) });
    let net = sanitize_net_value(netsniff::state(), effective);
    Parts {
        live: live.to_string(),
        run: run.to_string(),
        config: config.to_string(),
        fun: fun.to_string(),
        net: net.to_string(),
    }
}

/// 抓包那一份里页面用得到的：模式 / 战场 / 禁约 / 3 类（`netScene`）与当前机变候选
/// （`netBounty`）。**DIY 映射必须给**（否则自选棋子只能画裸 id），别人的昵称照旧换 `P#`；
/// 种子、诊断计数、玩家禁用分组不进 OBS 页。
fn sanitize_net_value(state: netsniff::NetState, effective_round: i64) -> Value {
    let v = serde_json::to_value(&state).unwrap_or(Value::Null);
    sanitize_net_json(v, effective_round)
}

fn sanitize_net_json(mut v: Value, effective_round: i64) -> Value {
    let Some(o) = v.as_object_mut() else {
        return Value::Null;
    };
    // 页面上的 `syncNet` 只看 `running` / `lastError`：固定成「在跑、没报错」，不触发重开抓包
    o.insert("running".into(), json!(true));
    o.insert("port".into(), json!(0));
    o.insert("endedAt".into(), json!(0));
    o.insert(
        "stats".into(),
        json!({
            "frames": 0, "syncs": 0, "streams": 0, "pkts": 0, "ours": 0,
            "lastError": "", "lastStream": "", "bound": ""
        }),
    );
    if let Some(scene) = o.get_mut("scene").and_then(Value::as_object_mut) {
        scene.insert("stageSeed".into(), json!(0));
        if effective_round < 15 {
            scene.insert("hiddenBossId".into(), Value::Null);
        }
        let self_idx = scene.get("selfIndex").and_then(Value::as_i64).unwrap_or(0);
        if let Some(players) = scene.get_mut("players").and_then(Value::as_array_mut) {
            for p in players {
                let idx = p.get("index").and_then(Value::as_i64).unwrap_or(0);
                let diy = p.get("diy").cloned().unwrap_or_else(|| json!([]));
                let nick = p
                    .get("nick")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let mut slim = serde_json::Map::new();
                slim.insert("index".into(), json!(idx));
                slim.insert("diy".into(), diy);
                // 自己保留昵称，别人一律 P#
                slim.insert(
                    "nick".into(),
                    json!(if self_idx != 0 && idx == self_idx {
                        nick
                    } else {
                        format!("P{idx}")
                    }),
                );
                *p = Value::Object(slim);
            }
        }
    }
    if let Some(bounty) = o.get_mut("bounty").and_then(Value::as_object_mut) {
        bounty.insert("seed".into(), json!(0));
    }
    v
}

/// 配置里给 OBS 页面那一份：只保留页面用得到的；窗口布局 / 宽度不跟桌面窗口走。
fn config_value(cfg: &Config) -> Value {
    json!({
        "alwaysOnTop": true,
        "hudRun": Value::Null,
        // OBS 里六张卡固定全显示、全展开（不受桌面窗口偏好影响）
        "liveWidth": Value::Null,
        "liveCards": Value::Null,
        "hudPos": Value::Null,
        "hudInfoPos": Value::Null,
        "hudInfoSize": Value::Null,
        "hotkeys": Value::Null,
        "act3StageCalibrations": Value::Null,
        "chessBonus": cfg.chess_bonus,
        "recordOutputTotal": cfg.record_output_total,
    })
}

/// `HudRun` 去掉排期指纹（`battleSig` 由 15 回合的类型拼成，是未来排期的泄漏面）。
fn sanitize_hud_run_value(mut v: Value) -> Value {
    if !v.is_object() {
        return Value::Null;
    }
    if let Some(o) = v.as_object_mut() {
        o.remove("battleSig");
    }
    v
}

/// 实况快照 → 可上屏的直播快照（ADR-0226 §3）。
fn sanitize_live_value(mut v: Value, hud_round: i64) -> Value {
    let status_round = v
        .pointer("/status/round")
        .and_then(Value::as_i64)
        .filter(|r| *r > 0);
    let effective = status_round.unwrap_or(hud_round);

    // 排期：只留 ≤ 当前回合的（桌面实况窗的「出现回合」也只数到这里）
    if let Some(rounds) = v.get_mut("rounds").and_then(Value::as_object_mut) {
        rounds.retain(|k, _| {
            k.parse::<i64>()
                .map(|r| r <= effective)
                .unwrap_or(false)
        });
    }
    if let Some(scene) = v.get_mut("scene").and_then(Value::as_object_mut) {
        scene.insert("stageSeed".into(), json!(0));
        scene.insert("addr".into(), json!(""));
        // 隐藏首领只到第 15 回合才开始下发（桌面的「隐秘核心」也是 R15 起才出现）
        if effective < 15 {
            scene.insert("hiddenBossId".into(), Value::Null);
        }
    }
    if let Some(session) = v.get_mut("session").and_then(Value::as_object_mut) {
        session.insert("seed".into(), json!(0));
        session.insert("saved".into(), Value::Null);
    }
    if let Some(bounty) = v.get_mut("bounty").and_then(Value::as_object_mut) {
        bounty.insert("addr".into(), json!(""));
    }

    anonymize_players(&mut v);

    // 诊断 / 运行态字段不进 OBS 页面
    if let Some(o) = v.as_object_mut() {
        for k in [
            "classAddr",
            "pid",
            "scannedMs",
            "enemyStats",
            "enemyStatsRound",
            "enemyStatsAt",
            "roundsSeed",
            "elevated",
            "error",
            "note",
        ] {
            o.remove(k);
        }
    }
    v
}

/// 别人 → `P<序号>`；自己保留昵称。读不到自己是谁时全部匿名（宁可保守）。
fn anonymize_players(v: &mut Value) {
    let self_index = v
        .pointer("/records/selfIndex")
        .and_then(Value::as_i64)
        .filter(|i| *i > 0)
        .or_else(|| {
            v.pointer("/scene/selfIndex")
                .and_then(Value::as_i64)
                .filter(|i| *i > 0)
        });
    if let Some(players) = v.pointer_mut("/records/players").and_then(Value::as_array_mut) {
        for p in players {
            let idx = p.get("index").and_then(Value::as_i64).unwrap_or(0);
            if self_index != Some(idx) {
                if let Some(o) = p.as_object_mut() {
                    o.insert("name".into(), Value::String(format!("P{idx}")));
                }
            }
        }
    }
    if let Some(players) = v.get_mut("lobbyPlayers").and_then(Value::as_array_mut) {
        for p in players {
            let uid = p.get("uid").and_then(Value::as_i64).unwrap_or(0);
            if self_index != Some(uid) {
                if let Some(o) = p.as_object_mut() {
                    o.insert("name".into(), Value::String(format!("P{uid}")));
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 趣味数据：驮兽储蓄罐的历史金币样本
// ---------------------------------------------------------------------------

/// 一条历史金币样本：`item` 是道具棋子 id，`gain = coinAfter - coinBefore`。
/// 名字过滤（驮兽储蓄罐）与 1~6 校验在页面侧用当前数据包做（Rust 没有静态表）。
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CoinSample {
    pub item: String,
    pub gain: i64,
}

struct CachedCoin {
    mtime: i64,
    size: u64,
    samples: Vec<CoinSample>,
}

fn coin_samples(hub: &Hub) -> Vec<CoinSample> {
    let Ok(dir) = history::matches_dir(&hub.app) else {
        return Vec::new();
    };
    let mut cache = hub.coin.lock().unwrap();
    coin_samples_in(&dir, &mut cache)
}

fn unix_millis(t: SystemTime) -> i64 {
    t.duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// 扫 `matches/`：按文件（路径 + mtime + size）缓存，只抽 `records.itemUses` 里
/// `coinBefore / coinAfter` 都在的条目。
fn coin_samples_in(
    dir: &Path,
    cache: &mut HashMap<String, CachedCoin>,
) -> Vec<CoinSample> {
    let mut out = Vec::new();
    let mut alive: HashSet<String> = HashSet::new();
    let Ok(rd) = std::fs::read_dir(dir) else {
        cache.clear();
        return out;
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if !history::is_match_file(&name) {
            continue;
        }
        let path = e.path();
        let key = path.to_string_lossy().to_string();
        alive.insert(key.clone());
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let size = meta.len();
        let mtime = unix_millis(meta.modified().unwrap_or(UNIX_EPOCH));
        if let Some(hit) = cache.get(&key) {
            if hit.mtime == mtime && hit.size == size {
                out.extend(hit.samples.iter().cloned());
                continue;
            }
        }
        let samples = if size > MAX_MATCH_BYTES {
            Vec::new()
        } else {
            match std::fs::read_to_string(&path) {
                Ok(text) => match serde_json::from_str::<Value>(&text) {
                    Ok(v) => coin_samples_of(&v),
                    Err(_) => Vec::new(),
                },
                Err(_) => Vec::new(),
            }
        };
        out.extend(samples.iter().cloned());
        cache.insert(
            key,
            CachedCoin {
                mtime,
                size,
                samples,
            },
        );
    }
    cache.retain(|k, _| alive.contains(k));
    out
}

/// JSON 的 `records.itemUses[]` → 金币样本（只留 coinBefore / coinAfter 都是数字的）。
fn coin_samples_of(v: &Value) -> Vec<CoinSample> {
    let mut out = Vec::new();
    let Some(items) = v.pointer("/records/itemUses").and_then(Value::as_array) else {
        return out;
    };
    for u in items {
        let Some(item) = u.get("item").and_then(Value::as_str) else {
            continue;
        };
        let Some(before) = u.get("coinBefore").and_then(Value::as_i64) else {
            continue;
        };
        let Some(after) = u.get("coinAfter").and_then(Value::as_i64) else {
            continue;
        };
        out.push(CoinSample {
            item: item.to_string(),
            gain: after - before,
        });
    }
    out
}

// ---------------------------------------------------------------------------
// HTTP
// ---------------------------------------------------------------------------

fn handle_request(
    req: Request<Incoming>,
    app: AppHandle,
    hub: Arc<Hub>,
    port: u16,
) -> Response<RespBody> {
    let host = req.headers().get(HOST).and_then(|v| v.to_str().ok());
    if !host_allowed(host, port) {
        return text_response(StatusCode::BAD_REQUEST, "bad host");
    }
    if req.method() != Method::GET {
        return make_response(
            StatusCode::METHOD_NOT_ALLOWED,
            "text/plain; charset=utf-8",
            Bytes::from_static(b"method not allowed"),
            &[("allow", "GET")],
        );
    }
    let path = req.uri().path().to_string();
    match path.as_str() {
        "/api/state" => {
            let state = hub.state.borrow().clone();
            make_response(
                StatusCode::OK,
                "application/json; charset=utf-8",
                Bytes::from(state.as_bytes().to_vec()),
                &[],
            )
        }
        "/api/events" => sse_response(&hub),
        "/" | "/obs" | "/obs.html" => serve_asset(&app, "obs.html"),
        p if p.starts_with("/api/") => text_response(StatusCode::NOT_FOUND, "not found"),
        p => match asset_key(p) {
            Some(key) => serve_asset(&app, &key),
            None => text_response(StatusCode::NOT_FOUND, "not found"),
        },
    }
}

fn text_response(status: StatusCode, text: &'static str) -> Response<RespBody> {
    make_response(
        status,
        "text/plain; charset=utf-8",
        Bytes::from_static(text.as_bytes()),
        &[],
    )
}

fn make_response(
    status: StatusCode,
    content_type: &str,
    body: Bytes,
    extra: &[(&str, &str)],
) -> Response<RespBody> {
    let mut builder = Response::builder()
        .status(status)
        .header(CONTENT_TYPE, content_type)
        .header(CACHE_CONTROL, "no-store")
        .header("x-content-type-options", "nosniff");
    for (k, v) in extra {
        builder = builder.header(*k, *v);
    }
    match builder.body(RespBody::Bytes(body)) {
        Ok(r) => r,
        Err(_) => Response::new(RespBody::Bytes(Bytes::new())),
    }
}

fn serve_asset(app: &AppHandle, key: &str) -> Response<RespBody> {
    let Some(asset) = app.asset_resolver().get(key.to_string()) else {
        return text_response(StatusCode::NOT_FOUND, "not found");
    };
    make_response(
        StatusCode::OK,
        &asset.mime_type,
        Bytes::from(asset.bytes),
        &[],
    )
}

fn sse_response(hub: &Arc<Hub>) -> Response<RespBody> {
    let (tx, rx) = mpsc::channel::<Bytes>(16);
    // 先订阅再读初始快照：中间的变化不会漏（重复一次也无所谓）
    let mut events = hub.events.subscribe();
    let initial = hub.state.borrow().clone();
    let hub2 = hub.clone();
    tokio::spawn(async move {
        if tx.send(sse_frame(&initial)).await.is_err() {
            return;
        }
        let mut beat = tokio::time::interval(Duration::from_secs(SSE_KEEPALIVE_SECS));
        beat.tick().await;
        loop {
            tokio::select! {
                _ = tx.closed() => break,
                got = events.recv() => {
                    match got {
                        Ok(s) => {
                            if tx.send(sse_frame(&s)).await.is_err() {
                                break;
                            }
                        }
                        Err(broadcast::error::RecvError::Lagged(_)) => {
                            let cur = hub2.state.borrow().clone();
                            if tx.send(sse_frame(&cur)).await.is_err() {
                                break;
                            }
                        }
                        Err(broadcast::error::RecvError::Closed) => break,
                    }
                }
                _ = beat.tick() => {
                    if tx.send(Bytes::from_static(b": keepalive\n\n")).await.is_err() {
                        break;
                    }
                }
            }
        }
    });
    match Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, "text/event-stream; charset=utf-8")
        .header(CACHE_CONTROL, "no-store")
        .header("x-content-type-options", "nosniff")
        .body(RespBody::Stream(rx))
    {
        Ok(r) => r,
        Err(_) => Response::new(RespBody::Bytes(Bytes::new())),
    }
}

fn sse_frame(data: &str) -> Bytes {
    let mut out = Vec::with_capacity(data.len() + 8);
    out.extend_from_slice(b"data: ");
    out.extend_from_slice(data.as_bytes());
    out.extend_from_slice(b"\n\n");
    Bytes::from(out)
}

/// `Host` 只认本机回环（防 DNS rebinding / 别的站点借浏览器打本机端口）。
fn host_allowed(host: Option<&str>, port: u16) -> bool {
    let Some(h) = host else {
        return false;
    };
    let h = h.trim().to_ascii_lowercase();
    h == format!("127.0.0.1:{port}") || h == format!("localhost:{port}")
}

/// 静态资源白名单：只放前端产物和数据包，不把 exe 里其它内嵌资源暴露出去。
fn asset_key(path: &str) -> Option<String> {
    let decoded = decode_percent(path)?;
    let key = decoded.strip_prefix('/').unwrap_or(&decoded);
    if key.is_empty() || key.contains("..") || key.contains('\\') || key.contains('\0') {
        return None;
    }
    let allowed = key == "obs.html"
        || key == "manifest.json"
        || ["assets/", "data/", "avatar/", "enemy/", "skill/", "stage-act3/", "ui/"]
            .iter()
            .any(|p| key.starts_with(p));
    if allowed {
        Some(key.to_string())
    } else {
        None
    }
}

fn decode_percent(path: &str) -> Option<String> {
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = hex_val(bytes[i + 1])?;
            let lo = hex_val(bytes[i + 2])?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// HTTP 响应体：一次性字节（静态资源 / JSON）或 SSE 流（mpsc → chunked）。
enum RespBody {
    Bytes(Bytes),
    Stream(mpsc::Receiver<Bytes>),
}

impl Body for RespBody {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        self: std::pin::Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
        match self.get_mut() {
            RespBody::Bytes(b) => {
                if b.is_empty() {
                    Poll::Ready(None)
                } else {
                    Poll::Ready(Some(Ok(Frame::data(std::mem::take(b)))))
                }
            }
            RespBody::Stream(rx) => rx.poll_recv(cx).map(|v| v.map(|b| Ok(Frame::data(b)))),
        }
    }

    fn size_hint(&self) -> SizeHint {
        match self {
            RespBody::Bytes(b) => SizeHint::with_exact(b.len() as u64),
            RespBody::Stream(_) => SizeHint::default(),
        }
    }

    fn is_end_stream(&self) -> bool {
        matches!(self, RespBody::Bytes(b) if b.is_empty())
    }
}

// ---------------------------------------------------------------------------
// Tauri 命令
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn obs_status(app: AppHandle) -> ObsStatus {
    status(&app)
}

#[tauri::command]
pub fn obs_set(app: AppHandle, enabled: bool, port: u16) -> Result<ObsStatus, String> {
    set(&app, enabled, port)
}

// ---------------------------------------------------------------------------
// 单测
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn live_fixture() -> Value {
        json!({
            "phase": "live",
            "running": true,
            "elevated": true,
            "pid": 4242,
            "classAddr": "0xdeadbeef",
            "scannedMs": 123,
            "rounds": {
                "1": [{ "key": "enemy_a", "count": 1 }],
                "2": [{ "key": "enemy_b", "count": 2 }],
                "15": []
            },
            "status": { "state": 4, "round": 1, "players": [] },
            "scene": {
                "modeId": "mode_multi_abyss",
                "bossId": "boss_4",
                "hiddenBossId": "boss_14",
                "stageSeed": 1271580115,
                "selfIndex": 1,
                "bannedBonds": ["x"],
                "addr": "0xscenedata"
            },
            "bounty": { "addr": "0xbounty", "total": 0 },
            "battlefield": "09",
            "records": {
                "selfIndex": 1,
                "players": [
                    { "index": 1, "name": "自己" },
                    { "index": 2, "name": "真名二" }
                ]
            },
            "session": { "startedAt": 1, "seed": 987, "saved": "C:\\matches\\x.json" },
            "season": { "state": "ok" },
            "lobbyPlayers": [
                { "uid": 1, "name": "自己" },
                { "uid": 3, "name": "真名三" }
            ],
            "enemyStats": [{ "id": "enemy_a" }],
            "enemyStatsRound": 1,
            "enemyStatsAt": 7,
            "endedSeq": 0,
            "error": null,
            "note": "x"
        })
    }

    #[test]
    fn 直播快照去掉未来回合和未到回合的隐藏首领() {
        let out = sanitize_live_value(live_fixture(), 1);
        let rounds = out["rounds"].as_object().unwrap();
        assert_eq!(rounds.keys().map(String::as_str).collect::<Vec<_>>(), vec!["1"]);
        assert!(out["scene"]["hiddenBossId"].is_null(), "R15 前不下发隐藏首领");
        assert_eq!(out["scene"]["stageSeed"], 0);
        assert_eq!(out["scene"]["addr"], "");
        assert_eq!(out["session"]["seed"], 0);
        assert!(out["session"]["saved"].is_null());
        assert_eq!(out["bounty"]["addr"], "");
        // 别人的名字替成 P#，自己的保留
        assert_eq!(out["records"]["players"][0]["name"], "自己");
        assert_eq!(out["records"]["players"][1]["name"], "P2");
        assert_eq!(out["lobbyPlayers"][0]["name"], "自己");
        assert_eq!(out["lobbyPlayers"][1]["name"], "P3");
        // 诊断字段不进直播快照
        for k in [
            "classAddr",
            "pid",
            "scannedMs",
            "enemyStats",
            "enemyStatsRound",
            "enemyStatsAt",
            "elevated",
            "error",
            "note",
        ] {
            assert!(out.get(k).is_none(), "{k} 还在");
        }
        assert_eq!(out["phase"], "live");
        assert_eq!(out["battlefield"], "09");
    }

    #[test]
    fn 第15回合才下发隐藏首领和整份回合表() {
        let mut v = live_fixture();
        v["status"]["round"] = json!(15);
        let out = sanitize_live_value(v, 15);
        assert_eq!(out["scene"]["hiddenBossId"], "boss_14");
        assert_eq!(out["rounds"].as_object().unwrap().len(), 3);
    }

    #[test]
    fn 没有状态对象时按记录板回合过滤() {
        let mut v = live_fixture();
        v["status"] = Value::Null;
        let out = sanitize_live_value(v, 2);
        let keys: Vec<&String> = out["rounds"].as_object().unwrap().keys().collect();
        assert_eq!(keys, vec!["1", "2"]);
        assert!(out["scene"]["hiddenBossId"].is_null());
    }

    #[test]
    fn 读不到自己是谁时全部匿名() {
        let mut v = live_fixture();
        v["records"]["selfIndex"] = json!(0);
        v["scene"]["selfIndex"] = json!(0);
        let out = sanitize_live_value(v, 1);
        assert_eq!(out["records"]["players"][0]["name"], "P1");
        assert_eq!(out["records"]["players"][1]["name"], "P2");
    }

    #[test]
    fn 抓包快照只留diy映射与当前悬赏候选() {
        let v = sanitize_net_json(
            json!({
                "running": false,
                "port": 6101,
                "endedAt": 5,
                "stats": { "frames": 3, "lastError": "x" },
                "scene": {
                    "modeId": "mode_multi_abyss",
                    "stageId": "act3autochess_m03",
                    "bossId": "boss_4",
                    "hiddenBossId": "boss_14",
                    "stageSeed": 99,
                    "selfIndex": 1,
                    "bannedBonds": ["x"],
                    "enemyTypes": ["DOT"],
                    "players": [
                        { "index": 1, "uid": "u1", "bandId": "b1", "nick": "自己",
                          "bannedUnits": [{ "bondId": "x", "chessIdentifiers": [1] }],
                          "diy": [{ "chessId": "chess_char_5_diy1_a", "charId": "char_1" }] },
                        { "index": 2, "uid": "u2", "bandId": "b2", "nick": "真名二",
                          "bannedUnits": [], "diy": [] }
                    ],
                    "state": 3,
                    "round": 1,
                    "gotAt": 1,
                    "src": "net"
                },
                "bounty": {
                    "round": 3, "slots": [], "picks": [], "spId": "x",
                    "finTs": 1, "seed": 99, "gotAt": 1, "src": "net"
                }
            }),
            1,
        );
        assert_eq!(v["running"], true);
        assert_eq!(v["port"], 0);
        assert_eq!(v["endedAt"], 0);
        assert_eq!(v["stats"]["frames"], 0);
        assert_eq!(v["scene"]["stageSeed"], 0);
        assert!(v["scene"]["hiddenBossId"].is_null(), "R15 前不下发隐藏首领");
        assert_eq!(v["scene"]["stageId"], "act3autochess_m03");
        assert_eq!(v["scene"]["players"][0]["nick"], "自己");
        assert_eq!(v["scene"]["players"][1]["nick"], "P2");
        assert_eq!(v["scene"]["players"][0]["diy"][0]["charId"], "char_1");
        assert!(v["scene"]["players"][0].get("uid").is_none());
        assert!(v["scene"]["players"][0].get("bannedUnits").is_none());
        assert_eq!(v["bounty"]["seed"], 0);
        assert_eq!(v["bounty"]["round"], 3);

        // R15 起放行隐藏首领
        let v15 = sanitize_net_json(
            json!({ "scene": { "hiddenBossId": "bosshidden" } }),
            15,
        );
        assert_eq!(v15["scene"]["hiddenBossId"], "bosshidden");

        // 非对象（快照失败）不炸
        assert!(sanitize_net_json(Value::Null, 1).is_null());
    }

    #[test]
    fn 直播快照的_hudrun_不带排期指纹() {
        let out = sanitize_hud_run_value(json!({
            "round": 3,
            "bossId": "boss_4",
            "battleSig": "1:TIMES|2:ELEMENT|..."
        }));
        assert!(out.get("battleSig").is_none());
        assert_eq!(out["bossId"], "boss_4");
        assert_eq!(out["round"], 3);
        assert!(sanitize_hud_run_value(Value::Null).is_null());
    }

    #[test]
    fn 直播配置把窗口布局与宽度置空() {
        let cfg = Config::default();
        let v = config_value(&cfg);
        assert!(v["hudRun"].is_null());
        assert!(v["liveWidth"].is_null());
        assert!(v["liveCards"].is_null());
        assert!(v["hudPos"].is_null());
        assert_eq!(v["recordOutputTotal"], false);
    }

    #[test]
    fn 金币样本只取前后都在的使用() {
        let v = json!({
            "records": {
                "itemUses": [
                    { "item": "chess_item_3_11_e_a", "coinBefore": 11, "coinAfter": 16 },
                    { "item": "chess_item_3_11_e_a", "coinBefore": 5, "coinAfter": 5 },
                    { "item": "chess_item_x", "coinBefore": null, "coinAfter": 4 },
                    { "item": "chess_item_3_11_e_b" },
                    { "item": "chess_item_3_11_e_b", "coinBefore": 9, "coinAfter": 10 }
                ]
            }
        });
        let s = coin_samples_of(&v);
        assert_eq!(
            s,
            vec![
                CoinSample { item: "chess_item_3_11_e_a".into(), gain: 5 },
                CoinSample { item: "chess_item_3_11_e_a".into(), gain: 0 },
                CoinSample { item: "chess_item_3_11_e_b".into(), gain: 1 },
            ]
        );
        assert!(coin_samples_of(&json!({})).is_empty());
    }

    #[test]
    fn host只认本机() {
        assert!(host_allowed(Some("127.0.0.1:17310"), 17310));
        assert!(host_allowed(Some("LOCALHOST:17310"), 17310));
        assert!(!host_allowed(Some("127.0.0.1:17311"), 17310));
        assert!(!host_allowed(Some("evil.example:17310"), 17310));
        assert!(!host_allowed(Some("192.168.1.2:17310"), 17310));
        assert!(!host_allowed(None, 17310));
    }

    #[tokio::test]
    async fn sse_stream_is_chunked_and_sent_before_the_connection_ends() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let svc = service_fn(|_req: Request<Incoming>| async {
                let (tx, rx) = mpsc::channel::<Bytes>(4);
                tokio::spawn(async move {
                    let _ = tx.send(Bytes::from_static(b"data: one\n\n")).await;
                    tokio::time::sleep(Duration::from_millis(80)).await;
                    let _ = tx.send(Bytes::from_static(b"data: two\n\n")).await;
                });
                let resp = Response::builder()
                    .status(StatusCode::OK)
                    .header(CONTENT_TYPE, "text/event-stream; charset=utf-8")
                    .body(RespBody::Stream(rx))
                    .unwrap();
                Ok::<_, Infallible>(resp)
            });
            let _ = http1::Builder::new()
                .serve_connection(TokioIo::new(stream), svc)
                .await;
        });

        let mut client = tokio::net::TcpStream::connect(addr).await.unwrap();
        client
            .write_all(b"GET /api/events HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .await
            .unwrap();
        let mut buf = vec![0u8; 1024];
        let mut got = Vec::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        loop {
            let n = tokio::time::timeout_at(deadline, client.read(&mut buf))
                .await
                .expect("SSE 超时（hyper 缓冲了未结束的流？）")
                .unwrap();
            if n == 0 {
                break;
            }
            got.extend_from_slice(&buf[..n]);
            let text = String::from_utf8_lossy(&got);
            if text.contains("data: one") && text.contains("data: two") {
                break;
            }
        }
        let text = String::from_utf8_lossy(&got);
        assert!(
            text.to_ascii_lowercase().contains("transfer-encoding: chunked"),
            "不是 chunked：{text}"
        );
        assert!(text.contains("data: one"), "{text}");
        assert!(text.contains("data: two"), "{text}");
        server.abort();
    }

    #[test]
    fn 静态资源只放前端产物与数据包() {
        assert_eq!(asset_key("/obs.html"), Some("obs.html".into()));
        assert_eq!(asset_key("/assets/index-abc.js"), Some("assets/index-abc.js".into()));
        assert_eq!(asset_key("/data/autochess_bonds.json"), Some("data/autochess_bonds.json".into()));
        assert_eq!(asset_key("/avatar/char_1.png"), Some("avatar/char_1.png".into()));
        assert_eq!(asset_key("/ui/autochess/_manifest.json"), Some("ui/autochess/_manifest.json".into()));
        assert_eq!(asset_key("/manifest.json"), Some("manifest.json".into()));
        assert_eq!(asset_key("/api/state"), None);
        assert_eq!(asset_key("/../secrets.txt"), None);
        assert_eq!(asset_key("/%2e%2e/secrets.txt"), None);
        assert_eq!(asset_key("/Cargo.toml"), None);
        assert_eq!(asset_key("/assets/../data/x.json"), None);
        assert_eq!(asset_key("/%zz"), None);
    }
}
