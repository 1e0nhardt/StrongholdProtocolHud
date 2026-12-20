//! 对局历史（ADR-0065）：把 `matches/match-*.json(.gz)` 读回来，给「对局记录」块的历史视图用。
//!
//! 这三件事都在这一层定：
//!   ① **只读**：本模块不改落盘格式、不碰游戏进程。唯一的写操作是 `history_delete`（用户主动
//!      删一份，前端两步确认）—— 删文件并把那一行从 `saved-seeds.tsv` 里摘掉；
//!   ② **认文件、不认路径**：前端只传**文件名**（IPC 面不给任意文件读），这里再按白名单校验
//!      一次（`match-*.json`、单段路径、不许 `..`）；
//!   ③ **摘要按 mtime + size 缓存**：一局 JSON 84 KB ~ 345 KB，列表只取十几格；文件没变就不
//!      重解析，目录里几十上百份也只付一次解析成本。
//!
//! 落盘那侧（`settlement::MatchDocument` / `memrounds::write_match_plan`，ADR-0047 §8 /
//! ADR-0050 §5 / ADR-0214）写的是「结算那一拍的全部现场」，这里**不假设**哪一格一定在：
//! `abandoned` 那份没有 `status`，老文件的 `endReason` 也可能缺 —— 缺就退回下一档，
//! 绝不因为一格缺失把整份丢掉。

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use serde::Serialize;
use tauri::Manager;

use crate::settlement;

/// 单份记录的上限（正常 84 KB ~ 345 KB；再大就是被别的程序写坏了，别整份读进内存）
const MAX_MATCH_BYTES: u64 = 64 * 1024 * 1024;

/// 一位玩家的一行摘要（列表里画「1e0nhardt(我)❤19」那一行）
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchPlayerBrief {
    /// 玩家序号（1~4）
    pub index: i32,
    /// 昵称（读不到 = 空串，界面写「玩家 N」）
    pub name: String,
    /// 策略 id（`band_*`；空串 = 没读到）
    pub band: String,
    /// 结算那一拍的生命
    pub hp: i32,
    /// 这个人整局漏了几只（`records.players[].escaped` 的条数）
    pub leaks: i32,
    /// 是不是「自己」（`selfIndex`）
    pub me: bool,
}

/// 一局的结算结论（`records.settle`；ADR-0174）。老存档 / 中途退出没有这一格 → `None`。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchSettleBrief {
    /// `hideWin` / `hideFail` / `normWin` / `normFail` / `earlyFail` / `unknown`（文案由前端定）
    pub kind: String,
    /// 读到结论的那一回合（提前阵亡 = 死在哪一回合）
    pub round: i32,
}

/// 一份记录的摘要（列表的一行）。**全部字段都允许缺**：缺就是 0 / 空串，界面照实写「—」。
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchSummary {
    /// 文件名（`match-…json`，也是 `history_get` / `history_delete` 的唯一入参）
    pub file: String,
    /// 文件字节数（列表底部报总量）
    pub size: u64,
    /// 文件最后修改时刻（Unix 毫秒；缓存判据之一）
    pub mtime: i64,
    /// 落盘时刻（Unix 秒）
    pub saved_at: i64,
    /// 开始 / 结束（Unix 秒；结束 0 = 没结束）
    pub started_at: i64,
    pub ended_at: i64,
    /// `settle` / `abandoned` / `unknown`（老文件可能缺）
    pub end_reason: String,
    /// 本局获得的奖杯（`records.trophy`；老存档没有这一格 → `None`）
    pub trophy: Option<i32>,
    /// 本局怎么结束的（`records.settle`；老存档 / 中途退出没有这一格 → `None`）
    pub settle: Option<MatchSettleBrief>,
    /// 这一局的种子（`stageSeed`；0 = 没读到）
    pub stage_seed: i64,
    /// 会话最后停在哪一档（准备阶段 / 备战 / 结算…）
    pub phase: String,
    /// 模式 / 首领 / 隐秘首领（`netScene` 优先，`scene` 兜底）
    pub mode_id: String,
    pub boss_id: String,
    pub hidden_boss_id: String,
    /// 战场两位编号（`"09"`）。`hudRun.battlefieldNo` 优先，缺了从 `netScene.stageId` 解
    pub battlefield_no: String,
    /// 本局抽中的 3 类特训（`REBORN` / `ELEMENT` / …；空 = 没读到）
    pub enemy_types: Vec<String>,
    /// 「自己」是 4 人里的哪一个（0 = 没读到）
    pub self_index: i32,
    pub self_hp: i32,
    pub self_leaks: i32,
    /// 整局漏怪流水条数（与记录板同口径：所有回合相加，不是掉血量）
    pub leaks: i32,
    /// 打过几回合（`status.round` → 各玩家 `rounds[].round` 最大值 → 0）
    pub max_round: i32,
    pub players: Vec<MatchPlayerBrief>,
    /// 非空 = 这份 JSON 读不了 / 结构不对（列表标红，仍然允许删）
    pub parse_error: Option<String>,
}

/// `history_list` 的返回：目录 + 全部摘要（按开始时间倒序）
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryIndex {
    /// `matches\` 的绝对路径（列表底部悬停 / 「在文件夹中显示」用）
    pub dir: String,
    pub matches: Vec<MatchSummary>,
}

/// mtime + size 没变就不重解析
struct Cached {
    mtime: i64,
    size: u64,
    summary: MatchSummary,
}

fn cache() -> &'static Mutex<HashMap<String, Cached>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Cached>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// `%APPDATA%\com.arknights.strongholdhud\matches`
pub(crate) fn matches_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map(|d| d.join("matches"))
        .map_err(|e| format!("拿不到数据目录：{e}"))
}

/// 文件名白名单：`match-*.json` / `match-*.json.gz`、只有一段路径、字符集受限。
///
/// 为什么不在前端拼路径：IPC 面一旦接受路径，任意读盘就成了一个随手可用的口子
/// （`..\config.json` 这种），而这里只需要「这个目录里的一份记录」。
pub(crate) fn is_match_file(name: &str) -> bool {
    if !name.starts_with("match-") || !(name.ends_with(".json") || name.ends_with(".json.gz")) {
        return false;
    }
    if name.len() > 200 {
        return false;
    }
    // 单段路径：不含分隔符 / 冒号 / `..`
    if name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']) || name.contains("..") {
        return false;
    }
    name.chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// 文件名 → 路径（只允许 `matches\` 直系子项）
fn match_path_in(dir: &Path, file: &str) -> Result<PathBuf, String> {
    if !is_match_file(file) {
        return Err(format!("不是一份对局记录：{file}"));
    }
    let path = dir.join(file);
    // 再验一次「父目录真的是 matches\」（`join` 不会越界，这里只是把不变式写死）
    if path.parent() != Some(dir) {
        return Err(format!("路径越界：{file}"));
    }
    Ok(path)
}

#[cfg(target_os = "windows")]
fn match_path(app: &tauri::AppHandle, file: &str) -> Result<PathBuf, String> {
    match_path_in(&matches_dir(app)?, file)
}

fn unix_millis(t: std::time::SystemTime) -> i64 {
    t.duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// `value` 里那一格是不是非空字符串（空串当没有 —— 落盘时缺字段会写成 `""` / `null`）
fn str_at(v: &serde_json::Value, key: &str) -> String {
    v.get(key).and_then(|x| x.as_str()).unwrap_or("").to_string()
}

fn i64_at(v: &serde_json::Value, key: &str) -> i64 {
    v.get(key).and_then(|x| x.as_i64()).unwrap_or(0)
}

fn obj_at<'a>(v: &'a serde_json::Value, key: &str) -> Option<&'a serde_json::Value> {
    v.get(key).filter(|x| x.is_object())
}

/// `netScene` → `scene` 的字符串回退链（抓包那份是权威，内存那份是兜底）
fn first_str(v: &serde_json::Value, keys: &[&str]) -> String {
    for key in keys {
        let mut cur = v;
        let mut ok = true;
        for part in key.split('.') {
            match cur.get(part) {
                Some(next) if !next.is_null() => cur = next,
                _ => {
                    ok = false;
                    break;
                }
            }
        }
        if !ok {
            continue;
        }
        if let Some(s) = cur.as_str() {
            if !s.is_empty() {
                return s.to_string();
            }
        }
    }
    String::new()
}

/// `act3autochess_m09` → `09`（抓包那份 `stageId` 是战场编号的权威来源，和 `HudRun` 同口径）
fn battlefield_of_stage_id(stage_id: &str) -> String {
    let tail = stage_id.rsplit("_m").next().unwrap_or("");
    let digits: String = tail.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        String::new()
    } else if digits.len() == 1 {
        format!("0{digits}")
    } else {
        digits
    }
}

/// 摘要：**逐格取、缺就退回下一档**。解析失败的那份也能给出一行（`parse_error` 非空）。
fn summary_of(file: &str, size: u64, mtime: i64, v: &serde_json::Value) -> MatchSummary {
    let saved_at = i64_at(v, "savedAt");
    let mut started_at = i64_at(v, "startedAt");
    if started_at <= 0 {
        started_at = saved_at;
    }
    // 种子可以是负数（`-261322848` 那种就是真种子），所以只判 0，不夹取
    let mut stage_seed = i64_at(v, "stageSeed");
    if stage_seed == 0 {
        stage_seed = obj_at(v, "scene")
            .map(|s| i64_at(s, "stageSeed"))
            .unwrap_or(0);
    }
    if stage_seed == 0 {
        stage_seed = obj_at(v, "netScene")
            .map(|s| i64_at(s, "stageSeed"))
            .unwrap_or(0);
    }
    let boss_id = first_str(v, &["netScene.bossId", "scene.bossId", "hudRun.bossId"]);
    let hidden_boss_id = first_str(v, &["netScene.hiddenBossId", "scene.hiddenBossId"]);
    let mode_id = first_str(v, &["netScene.modeId", "scene.modeId"]);
    let end_reason = match str_at(v, "endReason").as_str() {
        "" => "unknown".to_string(),
        s => s.to_string(),
    };
    let mut battlefield_no = first_str(v, &["hudRun.battlefieldNo"]);
    if battlefield_no.is_empty() {
        battlefield_no = battlefield_of_stage_id(&first_str(v, &["netScene.stageId"]));
    }
    // 3 类特训：`netScene.enemyTypes` 是抓包原值（权威），`hudRun.enemyTypes` 是记录板抄的一份
    let mut enemy_types: Vec<String> = Vec::new();
    for pointer in ["/netScene/enemyTypes", "/hudRun/enemyTypes"] {
        let Some(arr) = v.pointer(pointer).and_then(|a| a.as_array()) else {
            continue;
        };
        if arr.is_empty() {
            continue;
        }
        enemy_types = arr
            .iter()
            .filter_map(|x| x.as_str())
            .map(|s| s.to_string())
            .collect();
        break;
    }

    let status_round = obj_at(v, "status")
        .map(|s| i64_at(s, "round"))
        .unwrap_or(0);
    let records = obj_at(v, "records");
    // 结算结论（ADR-0174）与奖杯派生都在 settlement；列表摘要和详情注入共用同一套规则。
    let settle = records
        .and_then(settlement::settle_of_json)
        .map(|s| MatchSettleBrief {
            kind: s.kind,
            round: s.round,
        });
    // 奖杯：文件里记到的优先；没记到（老存档 / 探针没定位到）就按结算结论和奖杯表推
    let trophy = records.and_then(|r| settlement::trophy_of_json(r, &mode_id));
    let self_index = records
        .map(|r| i64_at(r, "selfIndex"))
        .unwrap_or(0)
        .max(obj_at(v, "scene").map(|s| i64_at(s, "selfIndex")).unwrap_or(0))
        .max(
            obj_at(v, "netScene")
                .map(|s| i64_at(s, "selfIndex"))
                .unwrap_or(0),
        ) as i32;

    let mut players: Vec<MatchPlayerBrief> = Vec::new();
    let mut max_round = status_round as i32;
    let mut leaks = 0i32;
    if let Some(rec) = records {
        if let Some(list) = rec.get("players").and_then(|p| p.as_array()) {
            for p in list {
                let index = i64_at(p, "index") as i32;
                if index <= 0 {
                    continue;
                }
                let escaped = p
                    .get("escaped")
                    .and_then(|e| e.as_array())
                    .map(|a| a.len())
                    .unwrap_or(0) as i32;
                leaks += escaped;
                if let Some(rounds) = p.get("rounds").and_then(|r| r.as_array()) {
                    for r in rounds {
                        let n = i64_at(r, "round") as i32;
                        if n > max_round {
                            max_round = n;
                        }
                    }
                }
                players.push(MatchPlayerBrief {
                    index,
                    name: str_at(p, "name"),
                    band: str_at(p, "band"),
                    hp: i64_at(p, "hp") as i32,
                    leaks: escaped,
                    me: index == self_index,
                });
            }
        }
        // `status` 缺（中途退出那份）时，`records.escapes` 才是整局流水
        if leaks == 0 {
            leaks = rec
                .get("escapes")
                .and_then(|e| e.as_array())
                .map(|a| a.len())
                .unwrap_or(0) as i32;
        }
    }
    players.sort_by_key(|p| p.index);
    let self_row = players.iter().find(|p| p.me);
    MatchSummary {
        file: file.to_string(),
        size,
        mtime,
        saved_at,
        started_at,
        ended_at: i64_at(v, "endedAt"),
        end_reason,
        trophy,
        settle,
        stage_seed,
        phase: str_at(v, "phase"),
        mode_id,
        boss_id,
        hidden_boss_id,
        battlefield_no,
        enemy_types,
        self_index,
        self_hp: self_row.map(|p| p.hp).unwrap_or(0),
        self_leaks: self_row.map(|p| p.leaks).unwrap_or(0),
        leaks,
        max_round,
        players,
        parse_error: None,
    }
}

/// 读一份文件 → 摘要（读不到 / 解析失败都写进 `parse_error`，不返回 Err）
fn summary_of_path(file: &str, path: &Path, size: u64, mtime: i64) -> MatchSummary {
    let fail = |msg: String| MatchSummary {
        file: file.to_string(),
        size,
        mtime,
        started_at: mtime / 1000,
        parse_error: Some(msg),
        ..Default::default()
    };
    if size > MAX_MATCH_BYTES {
        return fail(format!("文件太大（{size} 字节），不敢整份读"));
    }
    match crate::matchfile::read_match_value(path) {
        Ok(v) => summary_of(file, size, mtime, &v),
        Err(e) => fail(e),
    }
}

/// 倒序：开始时间新的在前；同刻按文件名倒序（文件名前缀就是落盘时间）
fn sort_matches(list: &mut [MatchSummary]) {
    list.sort_by(|a, b| {
        b.started_at
            .cmp(&a.started_at)
            .then_with(|| b.file.cmp(&a.file))
    });
}

/// 扫一个目录 → 摘要（倒序）。**不碰 AppHandle**：命令层只负责把目录解析出来，这一层可以单测。
fn scan_dir(dir: &Path) -> Vec<MatchSummary> {
    let mut entries: Vec<(String, String, u64, i64)> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if !is_match_file(&name) {
                continue;
            }
            let Ok(meta) = e.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            entries.push((
                name.clone(),
                dir.join(&name).to_string_lossy().to_string(),
                meta.len(),
                unix_millis(meta.modified().unwrap_or(std::time::UNIX_EPOCH)),
            ));
        }
    }
    let mut out: Vec<MatchSummary> = Vec::new();
    let mut need: Vec<(String, String, u64, i64)> = Vec::new();
    {
        let c = cache().lock().unwrap();
        for (name, key, size, mtime) in &entries {
            match c.get(key) {
                Some(hit) if hit.size == *size && hit.mtime == *mtime => out.push(hit.summary.clone()),
                _ => need.push((name.clone(), key.clone(), *size, *mtime)),
            }
        }
    }
    let parsed: Vec<MatchSummary> = need
        .iter()
        .map(|(name, _key, size, mtime)| summary_of_path(name, &dir.join(name), *size, *mtime))
        .collect();
    {
        let mut c = cache().lock().unwrap();
        for (summary, (_name, key, size, mtime)) in parsed.iter().zip(need.iter()) {
            c.insert(
                key.clone(),
                Cached {
                    mtime: *mtime,
                    size: *size,
                    summary: summary.clone(),
                },
            );
        }
        // 只留这一遍还看得见的那些：文件被外部删掉也不该一直占着缓存
        let alive: HashSet<&str> = entries.iter().map(|e| e.1.as_str()).collect();
        c.retain(|k, _| alive.contains(k.as_str()));
    }
    out.extend(parsed);
    sort_matches(&mut out);
    out
}

/// 把旧的非压缩 `match-*.json` 迁成 `match-*.json.gz`（ADR-0234）。
///
/// 只迁能解析、且压缩往返后的 JSON 与原文件**语义相等**的：先写新的 gzip 文件并回读验证，
/// 再把 `saved-seeds.tsv` 里的路径改成新路径，最后才删旧文件。读不了 / 写失败的原样留着，
/// 不拿坏数据换一个「看起来更小」的文件。返回 `(成功份数, 失败份数)`；启动时调用一次。
pub(crate) fn compact_legacy_matches(dir: &Path) -> (usize, usize) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return (0, 0);
    };
    let mut names: Vec<String> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            (name.starts_with("match-") && name.ends_with(".json")).then_some(name)
        })
        .collect();
    names.sort();
    let mut ok = 0usize;
    let mut failed = 0usize;
    for name in names {
        let path = dir.join(&name);
        let target_name = format!("{name}.gz");
        let target = dir.join(&target_name);
        let raw = match std::fs::read(&path) {
            Ok(v) => v,
            Err(_) => {
                failed += 1;
                continue;
            }
        };
        let value: serde_json::Value = match serde_json::from_slice(&raw) {
            Ok(v) => v,
            Err(_) => {
                failed += 1;
                continue;
            }
        };
        let mut expected_plain: Option<Vec<u8>> = None;
        if !target.exists() {
            // 旧档只删字符串外的空白，数字词法与字符串转义保持原样，不经过 Value 重序列化。
            let min = crate::matchfile::strip_json_whitespace(&raw);
            if !matches!(serde_json::from_slice::<serde_json::Value>(&min), Ok(v) if v == value) {
                failed += 1;
                continue;
            }
            let bytes = match crate::matchfile::gzip_json_bytes(&min) {
                Ok(b) => b,
                Err(_) => {
                    failed += 1;
                    continue;
                }
            };
            let tmp = dir.join(format!(".{target_name}.tmp"));
            if std::fs::write(&tmp, bytes).is_err() {
                failed += 1;
                continue;
            }
            if std::fs::rename(&tmp, &target).is_err() {
                let _ = std::fs::remove_file(&tmp);
                failed += 1;
                continue;
            }
            expected_plain = Some(min);
        }
        // 无论是刚写的还是上次中断留下的新档，都必须回读成同一份 JSON 才删旧文件。
        let target_raw = match std::fs::read(&target) {
            Ok(v) => v,
            Err(_) => {
                failed += 1;
                continue;
            }
        };
        if let Some(expected) = &expected_plain {
            if crate::matchfile::decode_json_bytes(&target_raw).ok().as_deref() != Some(expected.as_slice()) {
                failed += 1;
                continue;
            }
        }
        if !matches!(crate::matchfile::read_match_value(&target), Ok(v) if v == value) {
            failed += 1;
            continue;
        }
        let index = dir.join("saved-seeds.tsv");
        let index_ok = match std::fs::read_to_string(&index) {
            Ok(text) => {
                let next = replace_index_path(&text, &path, &target);
                next == text || std::fs::write(&index, next).is_ok()
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
            Err(_) => false,
        };
        if !index_ok || std::fs::remove_file(&path).is_err() {
            failed += 1;
            continue;
        }
        ok += 1;
    }
    (ok, failed)
}

fn replace_index_path(text: &str, old: &Path, new: &Path) -> String {
    let old = old.to_string_lossy().to_lowercase();
    let new = new.to_string_lossy();
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        if let Some((seed, path)) = line.split_once('\t') {
            if path.trim().to_lowercase() == old {
                out.push_str(seed);
                out.push('\t');
                out.push_str(&new);
                out.push('\n');
                continue;
            }
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

fn list_impl(app: &tauri::AppHandle) -> Result<HistoryIndex, String> {
    let dir = matches_dir(app)?;
    Ok(HistoryIndex {
        dir: dir.to_string_lossy().to_string(),
        matches: scan_dir(&dir),
    })
}

fn get_in(dir: &Path, file: &str) -> Result<serde_json::Value, String> {
    let path = match_path_in(dir, file)?;
    let size = std::fs::metadata(&path)
        .map_err(|e| format!("读不到 {file}：{e}"))?
        .len();
    if size > MAX_MATCH_BYTES {
        return Err(format!("{file} 太大（{size} 字节）"));
    }
    crate::matchfile::read_match_value(&path).map_err(|e| format!("{file} 读取失败：{e}"))
}

fn get_impl(app: &tauri::AppHandle, file: &str) -> Result<serde_json::Value, String> {
    let mut v = get_in(&matches_dir(app)?, file)?;
    fill_inferred_trophy(&mut v);
    Ok(v)
}

/// **把推断的奖杯补进详情这份 JSON**（只改内存里这一份，不写回文件）：
/// 老存档 / 探针没定位到的那几局 `records.trophy` 是 `null`，按结算结论 + 难度查表补一个。
fn fill_inferred_trophy(v: &mut serde_json::Value) {
    let mode_id = first_str(v, &["netScene.modeId", "scene.modeId"]);
    let Some(records) = v.get_mut("records") else { return };
    let stored = records
        .get("trophy")
        .and_then(|x| x.as_i64())
        .is_some();
    if stored {
        return;
    }
    if let Some(t) = settlement::trophy_of_json(records, &mode_id) {
        if let Some(r) = records.as_object_mut() {
            r.insert("trophy".to_string(), serde_json::json!(t));
        }
    }
}

/// 把索引里指向这一份的那一行摘掉（纯函数，便于单测）。
///
/// 为什么要同步：`saved-seeds.tsv` 是「这一局已经落过盘」的账，删了文件还留着账，
/// 同一局再被扫到就不会重写一份（也就永远不会再出现）。删文件就一起删账。
fn index_without(text: &str, target: &Path) -> String {
    let want = target.to_string_lossy().to_lowercase();
    let mut out = String::new();
    for line in text.lines() {
        let path = line.split('\t').nth(1).unwrap_or("").trim().to_lowercase();
        if path == want {
            continue;
        }
        if line.trim().is_empty() {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

fn delete_in(dir: &Path, file: &str) -> Result<(), String> {
    let path = match_path_in(dir, file)?;
    std::fs::remove_file(&path)
        .map_err(|e| format!("删不掉 {file}：{e}"))?;
    cache()
        .lock()
        .unwrap()
        .remove(path.to_string_lossy().as_ref());
    // 索引是附带维护的：写不进去也不该谎报「没删掉」，文件已经没了
    let index = dir.join("saved-seeds.tsv");
    if let Ok(text) = std::fs::read_to_string(&index) {
        let _ = std::fs::write(&index, index_without(&text, &path));
    }
    Ok(())
}

fn delete_impl(app: &tauri::AppHandle, file: &str) -> Result<(), String> {
    delete_in(&matches_dir(app)?, file)
}

#[cfg(target_os = "windows")]
fn reveal_impl(app: &tauri::AppHandle, file: Option<String>) -> Result<(), String> {
    let dir = matches_dir(app)?;
    let mut cmd = std::process::Command::new("explorer");
    match file.as_deref().filter(|f| !f.is_empty()) {
        Some(f) => {
            let path = match_path(app, f)?;
            if !path.exists() {
                return Err(format!("{f} 已经不在了"));
            }
            // `/select,` 与路径同属一个参数；路径含空格必须带引号（explorer 自己会剥）
            cmd.arg(format!("/select,\"{}\"", path.display()));
        }
        None => {
            cmd.arg(&dir);
        }
    }
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("打不开资源管理器：{e}"))
}

#[cfg(not(target_os = "windows"))]
fn reveal_impl(_app: &tauri::AppHandle, _file: Option<String>) -> Result<(), String> {
    Err("只有 Windows 能定位到资源管理器".to_string())
}

// ---- 命令面：四条，除 delete 外全只读 ----

/// 扫 `matches\`，把每份记录的摘要给前端（按开始时间倒序）
#[tauri::command]
pub async fn history_list(app: tauri::AppHandle) -> Result<HistoryIndex, String> {
    tauri::async_runtime::spawn_blocking(move || list_impl(&app))
        .await
        .map_err(|e| format!("列表线程挂了：{e}"))?
}

/// 读一整份（前端自己再用 `playerViewsOf` 摊成卡片）
#[tauri::command]
pub async fn history_get(app: tauri::AppHandle, file: String) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || get_impl(&app, &file))
        .await
        .map_err(|e| format!("读盘线程挂了：{e}"))?
}

/// 删一份（同时摘掉 `saved-seeds.tsv` 的那一行）
#[tauri::command]
pub async fn history_delete(app: tauri::AppHandle, file: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || delete_impl(&app, &file))
        .await
        .map_err(|e| format!("删除线程挂了：{e}"))?
}

/// 在资源管理器里定位（`file` 为空 = 打开 `matches\`）
#[tauri::command]
pub async fn history_reveal(app: tauri::AppHandle, file: Option<String>) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || reveal_impl(&app, file))
        .await
        .map_err(|e| format!("定位线程挂了：{e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 一局「正常结算」的最小样本：两块玩家、3 回合、2 条漏怪流水
    const SETTLE: &str = r#"{
      "savedAt": 1795516131,
      "startedAt": 1795513100,
      "endedAt": 1795516100,
      "endReason": "settle",
      "stageSeed": 1271580115,
      "phase": "结算",
      "scene": { "modeId": "mode_multi_abyss", "bossId": "boss_11", "hiddenBossId": "boss_14",
                 "stageSeed": 1271580115, "selfIndex": 1, "bannedBonds": [], "addr": "0x2C0A79780" },
      "netScene": { "modeId": "mode_multi_abyss", "stageId": "act3autochess_m09",
                    "bossId": "boss_11", "hiddenBossId": "boss_14", "stageSeed": 1271580115,
                    "selfIndex": 1, "bannedBonds": [], "enemyTypes": ["REBORN", "ELEMENT", "CRITIC"],
                    "players": [], "state": 7, "round": 15, "gotAt": 1795513000, "src": "300" },
      "status": { "state": 7, "round": 15, "forceEnd": 1795516200, "escaped": 83,
                  "players": [ { "uid": 1, "hp": 19, "shopLv": 5, "finish": true, "connect": true, "state": 4 } ],
                  "selfTotal": 0, "selfKilled": 0, "selfEscaped": 0, "addr": "0x1", "chain": true },
      "hudRun": { "round": 15, "bossId": "boss_11", "enemyTypes": [], "bannedBonds": [], "battlefieldNo": "09" },
      "records": {
        "selfIndex": 1,
        "trophy": 6,
        "settle": { "round": 15, "state": 1, "kind": "hideWin",
                    "bosses": [ { "bossId": "boss_4", "dead": true, "hidden": false },
                                { "bossId": "boss_9", "dead": true, "hidden": true } ] },
        "players": [
          { "index": 1, "name": "1e0nhardt", "band": "band_random", "hp": 19, "shopLv": 5,
            "chess": [], "bonds": [],
            "rounds": [ { "round": 1, "chess": [], "bonds": [] }, { "round": 2, "chess": [], "bonds": [] } ],
            "bands": [ { "round": 1, "band": "band_random", "skill": "aceffect_band_86" } ],
            "escaped": [ { "round": 4, "owner": 1, "enemy": "enemy_1433_dsbasi", "token": false },
                         { "round": 4, "owner": 1, "enemy": "enemy_1437_dsfull", "token": false } ] },
          { "index": 2, "name": "太易", "band": "band_ducklord", "hp": 28, "shopLv": 5,
            "chess": [], "bonds": [], "rounds": [ { "round": 3, "chess": [], "bonds": [] } ],
            "bands": [], "escaped": [] }
        ],
        "escapes": [ { "round": 4, "owner": 1, "enemy": "enemy_1433_dsbasi", "token": false },
                     { "round": 4, "owner": 1, "enemy": "enemy_1437_dsfull", "token": false } ],
        "bounties": [], "picks": []
      }
    }"#;

    fn parsed(text: &str) -> serde_json::Value {
        serde_json::from_str(text).expect("样本必须是合法 JSON")
    }

    #[test]
    fn 正常结算那份的摘要() {
        let m = summary_of("match-x.json", 1234, 99, &parsed(SETTLE));
        assert_eq!(m.started_at, 1795513100);
        assert_eq!(m.ended_at, 1795516100);
        assert_eq!(m.end_reason, "settle");
        assert_eq!(m.trophy, Some(6));
        assert_eq!(
            m.settle,
            Some(MatchSettleBrief {
                kind: "hideWin".into(),
                round: 15
            }),
            "结算结论进摘要（ADR-0174）"
        );
        assert_eq!(m.stage_seed, 1271580115);
        assert_eq!(m.mode_id, "mode_multi_abyss");
        assert_eq!(m.boss_id, "boss_11");
        assert_eq!(m.hidden_boss_id, "boss_14");
        assert_eq!(m.battlefield_no, "09");
        assert_eq!(m.enemy_types, vec!["REBORN", "ELEMENT", "CRITIC"]);
        assert_eq!(m.self_index, 1);
        assert_eq!(m.self_hp, 19);
        assert_eq!(m.self_leaks, 2);
        assert_eq!(m.leaks, 2);
        assert_eq!(m.max_round, 15);
        assert_eq!(m.players.len(), 2);
        assert!(m.players[0].me);
        assert!(!m.players[1].me);
        assert!(m.parse_error.is_none());
    }

    #[test]
    fn 中途退出那份没有_status_也能给出摘要() {
        let text = r#"{
          "savedAt": 1795911241, "startedAt": 1795908438, "endedAt": 1795911241,
          "endReason": "abandoned", "stageSeed": 177263951, "phase": "准备阶段",
          "scene": { "modeId": "mode_multi_abyss", "bossId": "boss_4", "stageSeed": 177263951,
                     "selfIndex": 1, "bannedBonds": [], "addr": "0x1" },
          "hudRun": { "round": 5, "battlefieldNo": "12", "enemyTypes": [] },
          "records": { "selfIndex": 1, "players": [
              { "index": 1, "name": "我", "band": "band_random", "hp": 7, "shopLv": 3,
                "chess": [], "bonds": [], "bands": [],
                "rounds": [ { "round": 1, "chess": [], "bonds": [] }, { "round": 8, "chess": [], "bonds": [] } ],
                "escaped": [] },
              { "index": 4, "name": "队友", "band": "band_mlynar", "hp": 0, "shopLv": 1,
                "chess": [], "bonds": [], "bands": [], "rounds": [], "escaped": [] } ],
            "escapes": [] }
        }"#;
        let m = summary_of("match-y.json", 84, 1, &parsed(text));
        assert_eq!(m.end_reason, "abandoned");
        assert_eq!(m.trophy, None, "老存档没有 records.trophy");
        assert_eq!(m.settle, None, "中途退出没有结算对象");
        assert_eq!(m.battlefield_no, "12", "hudRun 优先");
        assert_eq!(m.max_round, 8, "status 缺 → 退回 records 的回合号");
        assert!(m.enemy_types.is_empty());
        assert_eq!(m.self_hp, 7);
        assert_eq!(m.leaks, 0);
    }

    #[test]
    fn 老存档没有奖杯时按结束状态推_并补进详情() {
        // 2026-12-14 06:17 那局（真实记录里 trophy=null + settle=normFail R14 终极）
        let text = r#"{
          "startedAt": 1, "endedAt": 2, "endReason": "settle",
          "scene": { "modeId": "mode_multi_abyss" },
          "records": { "selfIndex": 1, "trophy": null, "players": [], "escapes": [],
            "settle": { "round": 14, "state": 0, "kind": "normFail", "bosses": [] } } }"#;
        let m = summary_of("f.json", 1, 1, &parsed(text));
        assert_eq!(m.trophy, Some(3), "R14 失败、终极 → 通过 13 回合那档 3");
        let mut v = parsed(text);
        fill_inferred_trophy(&mut v);
        assert_eq!(v["records"]["trophy"], serde_json::json!(3), "详情也从内存补上");
        // 有实测值的优先（文件里 trophy=8 不会被推断覆盖）
        let text = r#"{ "scene": { "modeId": "mode_multi_abyss" },
          "records": { "trophy": 8, "players": [], "escapes": [],
            "settle": { "round": 15, "state": 1, "kind": "hideWin", "bosses": [] } } }"#;
        let m = summary_of("f.json", 1, 1, &parsed(text));
        assert_eq!(m.trophy, Some(8));
    }

    #[test]
    fn 缺_hudRun_时战场从_stageId_解() {
        let text = r#"{ "stageSeed": 1, "startedAt": 10,
          "netScene": { "stageId": "act3autochess_m03", "enemyTypes": ["DOT"] },
          "records": { "selfIndex": 0, "players": [], "escapes": [] } }"#;
        let m = summary_of("f.json", 1, 1, &parsed(text));
        assert_eq!(m.battlefield_no, "03");
        assert_eq!(m.end_reason, "unknown", "老文件没有 endReason");
        assert_eq!(m.leaks, 0);
        assert_eq!(m.self_hp, 0);
    }

    #[test]
    fn 文件名白名单挡住越界与陌生文件() {
        assert!(is_match_file("match-2026-11-29_21-04-29-1271580115-2C0A79780.json"));
        assert!(is_match_file("match-2026-11-29_03-48-49--261322848-3F23035A0.json"));
        assert!(is_match_file("match-2026-12-20_21-00-00-42-GZ.json.gz"));
        assert!(!is_match_file("match-2026-12-20_21-00-00-42-GZ.json.gz.bak"));
        assert!(!is_match_file("saved-seeds.tsv"));
        assert!(!is_match_file("../config.json"));
        assert!(!is_match_file("..\\config.json"));
        assert!(!is_match_file("match-../x.json"));
        assert!(!is_match_file("match-a:b.json"));
        assert!(!is_match_file("match-x.txt"));
        assert!(!is_match_file("other-x.json"));
    }

    #[test]
    fn 列表按开始时间倒序() {
        let mut list = vec![
            MatchSummary { file: "a".into(), started_at: 100, ..Default::default() },
            MatchSummary { file: "b".into(), started_at: 300, ..Default::default() },
            MatchSummary { file: "c".into(), started_at: 200, ..Default::default() },
        ];
        sort_matches(&mut list);
        assert_eq!(
            list.iter().map(|m| m.file.as_str()).collect::<Vec<_>>(),
            vec!["b", "c", "a"]
        );
    }

    #[test]
    fn 删一份就摘掉索引里那一行() {
        let target = Path::new("C:\\Users\\me\\AppData\\Roaming\\com.arknights.strongholdhud\\matches\\match-a.json");
        let text = "1\tC:\\Users\\me\\AppData\\Roaming\\com.arknights.strongholdhud\\matches\\match-a.json\n\
                    2\tC:\\Users\\me\\AppData\\Roaming\\com.arknights.strongholdhud\\matches\\match-b.json\n";
        let next = index_without(text, target);
        assert!(!next.contains("match-a.json"));
        assert!(next.contains("match-b.json"));
        assert_eq!(next.lines().count(), 1);
    }

    #[test]
    fn 解析失败也能给一行摘要() {
        let dir = std::env::temp_dir().join("sph-history-test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("match-broken.json");
        std::fs::write(&path, "{ not json").unwrap();
        let m = summary_of_path("match-broken.json", &path, 9, 1_700_000_000_000);
        assert!(m.parse_error.is_some());
        assert!(m.started_at > 0, "坏文件也要有排序用的时间");
        assert_eq!(m.file, "match-broken.json");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn 摘要序列化成_camel_case_给前端() {
        let m = summary_of("match-x.json", 1, 1, &parsed(SETTLE));
        let v = serde_json::to_value(&m).unwrap();
        for key in [
            "savedAt",
            "startedAt",
            "endedAt",
            "endReason",
            "stageSeed",
            "battlefieldNo",
            "enemyTypes",
            "selfIndex",
            "selfHp",
            "selfLeaks",
            "maxRound",
            "parseError",
            "modeId",
            "bossId",
            "hiddenBossId",
        ] {
            assert!(v.get(key).is_some(), "缺字段 {key}");
        }
        assert!(v.get("ended_at").is_none(), "不许漏出 snake_case");
        let first = &v["players"][0];
        for key in ["index", "name", "band", "hp", "leaks", "me"] {
            assert!(first.get(key).is_some(), "玩家摘要缺字段 {key}");
        }
    }

    /// 磁盘层整条链路：扫目录 → 读一份 → 删一份（`saved-seeds.tsv` 跟着走）。
    ///
    /// 这一层不碰 `AppHandle`，所以能拿临时目录跑完整流程 —— 命令里最容易错的三件事
    /// （只认 `match-*.json`、越界文件名拒绝、删文件同步删账）都在这里钉住。
    #[test]
    fn 目录层能扫能读能删并且索引同步() {
        let dir = std::env::temp_dir().join(format!("sph-history-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let a = "match-2026-11-29_03-48-49--261322848-3F23035A0.json";
        let b = "match-2026-11-29_21-04-29-1271580115-2C0A79780.json";
        std::fs::write(dir.join(a), SETTLE).unwrap();
        std::fs::write(
            dir.join(b),
            SETTLE.replace("\"startedAt\": 1795513100", "\"startedAt\": 1795519999"),
        )
        .unwrap();
        std::fs::write(dir.join("notes.txt"), "不是记录").unwrap();
        std::fs::write(
            dir.join("saved-seeds.tsv"),
            format!(
                "-261322848\t{}\n1271580115\t{}\n",
                dir.join(a).display(),
                dir.join(b).display()
            ),
        )
        .unwrap();

        let list = scan_dir(&dir);
        assert_eq!(list.len(), 2, "只认 match-*.json");
        assert_eq!(list[0].file, b, "开始时间新的在前");
        assert_eq!(list[1].file, a);

        let full = get_in(&dir, b).unwrap();
        assert!(full.get("records").is_some(), "整份要给 records");
        assert!(get_in(&dir, "../config.json").is_err(), "越界文件名要拒绝");
        assert!(get_in(&dir, "notes.txt").is_err(), "陌生文件要拒绝");

        delete_in(&dir, a).unwrap();
        assert!(!dir.join(a).exists());
        let tsv = std::fs::read_to_string(dir.join("saved-seeds.tsv")).unwrap();
        assert!(!tsv.contains(a), "索引里那一行要一起摘掉");
        assert!(tsv.contains(b), "别的行不许动");
        assert_eq!(scan_dir(&dir).len(), 1);
        assert!(delete_in(&dir, a).is_err(), "再删一次要报错，不许静默成功");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn gzip_档能扫能读能删() {
        let dir = std::env::temp_dir().join(format!("sph-history-gz-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = "match-2026-12-20_20-00-00-42-GZ.json.gz";
        let value = parsed(SETTLE);
        let bytes = crate::matchfile::encode_match_document(&value).unwrap();
        std::fs::write(dir.join(file), &bytes).unwrap();

        let list = scan_dir(&dir);
        assert_eq!(list.len(), 1, "match-*.json.gz 也要被认出来");
        assert_eq!(list[0].file, file);
        assert!(list[0].parse_error.is_none(), "gzip 摘要能读");
        assert_eq!(list[0].started_at, 1795513100);
        assert!(list[0].size < 2000, "摘要里的 size 是压缩后的文件字节");
        let full = get_in(&dir, file).unwrap();
        assert_eq!(full["stageSeed"], 1271580115);
        assert!(get_in(&dir, "match-x.json.gz").is_err(), "越界文件名要拒绝");
        delete_in(&dir, file).unwrap();
        assert!(!dir.join(file).exists());
        assert!(scan_dir(&dir).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn 旧json迁移成gzip并改索引() {
        let dir = std::env::temp_dir().join(format!("sph-history-migrate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let old_name = "match-2026-12-20_20-00-00-42-MIG.json";
        let new_name = format!("{old_name}.gz");
        let old = dir.join(old_name);
        std::fs::write(&old, SETTLE).unwrap();
        std::fs::write(
            dir.join("saved-seeds.tsv"),
            format!(
                "42\t{}\n7\t{}\n",
                old.display(),
                dir.join("other.json").display()
            ),
        )
        .unwrap();

        assert_eq!(compact_legacy_matches(&dir), (1, 0));
        assert!(!old.exists(), "验证通过后才删旧文件");
        assert!(dir.join(&new_name).exists());
        assert_eq!(
            crate::matchfile::read_match_value(&dir.join(&new_name)).unwrap(),
            parsed(SETTLE)
        );
        let tsv = std::fs::read_to_string(dir.join("saved-seeds.tsv")).unwrap();
        let lines: Vec<&str> = tsv.lines().collect();
        let new_path = dir.join(&new_name).to_string_lossy().to_string();
        assert!(lines[0].ends_with(&new_path));
        assert!(!lines.iter().any(|l| l.ends_with(old_name)), "索引里的旧路径要一起改");
        assert_eq!(compact_legacy_matches(&dir), (0, 0), "再跑一次是 no-op");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 真机样本探针（本机 `%APPDATA%` 有 `matches\` 才跑）：`cargo test --lib 真机 -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn 真机样本探一遍() {
        let Ok(appdata) = std::env::var("APPDATA") else {
            println!("没有 APPDATA，跳过");
            return;
        };
        let dir = std::path::Path::new(&appdata)
            .join("com.arknights.strongholdhud")
            .join("matches");
        let Ok(rd) = std::fs::read_dir(&dir) else {
            println!("没有 matches 目录：{}", dir.display());
            return;
        };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if !is_match_file(&name) {
                continue;
            }
            let meta = e.metadata().unwrap();
            let m = summary_of_path(
                &name,
                &e.path(),
                meta.len(),
                unix_millis(meta.modified().unwrap()),
            );
            println!(
                "{name}\n  reason={} round={} seed={} field={} boss={} types={:?} self={} hp={} leaks={} players={} err={:?}",
                m.end_reason,
                m.max_round,
                m.stage_seed,
                m.battlefield_no,
                m.boss_id,
                m.enemy_types,
                m.self_index,
                m.self_hp,
                m.leaks,
                m.players.len(),
                m.parse_error
            );
        }
    }
}
