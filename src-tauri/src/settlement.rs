//! 结算决定与对局文件（ADR-0214）。
//!
//! 这里只做纯决定：
//!   - 这一局要不要写 `matches/match-*.json.gz`（未结束 / 空记录 / 内存或磁盘已落盘 / 可写）；
//!   - 要写时，文件名和整份 `MatchDocument` 长什么样；
//!   - 结算结论 / 奖杯的派生规则（history 也复用）。
//!
//! 文件、锁、时钟、称号读取、`saved-seeds.tsv` 与探针都在 `memrounds` 的 adapter 里。
//! 本模块不读时钟、不碰文件、不读内存。

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;

use crate::memrounds::{LiveRound, LiveScene, LiveStatus, Records};
use crate::netsniff::NetScene;

/// 本局怎么结束的（`endReason`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EndReason {
    Settle,
    Abandoned,
}

impl EndReason {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            EndReason::Settle => "settle",
            EndReason::Abandoned => "abandoned",
        }
    }
}

/// 结算判定需要的事实；没有任何时钟 / 文件 / 内存句柄。
pub(crate) struct DecisionInput<'a> {
    pub records: &'a Records,
    pub scene: Option<&'a LiveScene>,
    pub status: Option<&'a LiveStatus>,
    pub started_at: i64,
    pub ended_at: i64,
    pub seed_fallback: i32,
    pub addr_fallback: &'a str,
    pub end_reason: EndReason,
    /// 内存里已经记下的落盘路径（`RecBook.saved_path`）。
    pub saved_in_memory: Option<&'a str>,
    /// `saved-seeds.tsv` 里这个 seed 已有的路径（adapter 查好传进来）。
    pub saved_on_disk: Option<&'a str>,
}

/// 判定结果：写入 / 直接采用旧路径 / 不写。
#[derive(Debug)]
pub(crate) enum Verdict {
    Save(SaveDraft),
    AlreadySaved(String),
    Nothing(Why),
}

/// 不写的原因（`AlreadySaved` 单列，因为它要带路径）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Why {
    NotEnded,
    Empty,
}

/// 判定要写之后、还没配时钟 / 环境的那份对局核心数据。
///
/// 同步称号读取在锁外完成，adapter 可把称号填进 `records.titles`，再调 [`SaveDraft::plan`]。
#[derive(Debug)]
pub(crate) struct SaveDraft {
    pub(crate) records: Records,
    pub(crate) scene: Option<LiveScene>,
    pub(crate) status: Option<LiveStatus>,
    pub(crate) started_at: i64,
    pub(crate) ended_at: i64,
    pub(crate) seed_fallback: i32,
    pub(crate) addr_fallback: String,
    pub(crate) end_reason: EndReason,
}

/// 时钟 adapter 给的两个值：`savedAt` 与文件名里的本地时间。
#[derive(Debug)]
pub(crate) struct SaveClock {
    pub saved_at: i64,
    /// `2026-12-15 20:00:00`（空格 / 冒号由模块换掉）。
    pub local_stamp: String,
}

/// 落盘时由环境 adapter 补进来的三样。
#[derive(Debug)]
pub(crate) struct MatchEnv {
    pub net_scene: Option<NetScene>,
    pub hud_run: Value,
    pub rounds: BTreeMap<u32, Vec<LiveRound>>,
}

/// 可以交给写盘 adapter 的完整计划。
#[derive(Debug)]
pub(crate) struct SavePlan {
    pub file_name: String,
    pub stage_seed: i32,
    pub document: MatchDocument,
}

/// `matches/match-*.json.gz` 的强类型形状：JSON 键由这个结构体拥有。
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MatchDocument {
    pub(crate) saved_at: i64,
    pub(crate) started_at: i64,
    pub(crate) ended_at: i64,
    pub(crate) end_reason: String,
    pub(crate) stage_seed: i32,
    pub(crate) phase: String,
    pub(crate) scene: Option<LiveScene>,
    pub(crate) net_scene: Option<NetScene>,
    pub(crate) status: Option<LiveStatus>,
    pub(crate) hud_run: Value,
    pub(crate) records: Records,
    pub(crate) rounds: BTreeMap<u32, Vec<LiveRound>>,
}

/// 判定这一局要不要落盘。
///
/// 顺序沿用现行口径：未结束 → 内存已落盘 → 空记录 → 磁盘已有 → 可写。
pub(crate) fn observe(input: DecisionInput<'_>) -> Verdict {
    if input.ended_at <= 0 {
        return Verdict::Nothing(Why::NotEnded);
    }
    if let Some(path) = input.saved_in_memory {
        return Verdict::AlreadySaved(path.to_string());
    }
    if !has_data(input.records) {
        return Verdict::Nothing(Why::Empty);
    }
    if let Some(path) = input.saved_on_disk {
        return Verdict::AlreadySaved(path.to_string());
    }
    Verdict::Save(SaveDraft {
        records: input.records.clone(),
        scene: input.scene.cloned(),
        status: input.status.cloned(),
        started_at: input.started_at,
        ended_at: input.ended_at,
        seed_fallback: input.seed_fallback,
        addr_fallback: input.addr_fallback.to_string(),
        end_reason: input.end_reason,
    })
}

/// 空记录不落盘（ADR-0050）：只有漏怪流水，或某位玩家有回合 / 漏怪明细才算有数据。
fn has_data(rec: &Records) -> bool {
    !rec.escapes.is_empty()
        || !rec.help_battles.is_empty()
        || rec
            .players
            .iter()
            .any(|p| !p.rounds.is_empty() || !p.escaped.is_empty())
}

/// seed 的落盘口径：场景里的 `stageSeed` 优先，0 时才用记录本兜底。
pub(crate) fn seed_of(scene: Option<&LiveScene>, fallback: i32) -> i32 {
    match scene.map(|s| s.stage_seed).unwrap_or(0) {
        0 => fallback,
        seed => seed,
    }
}

impl SaveDraft {
    /// 加上时钟与环境，产出文件名和完整的 `MatchDocument`。
    pub(crate) fn plan(self, clock: SaveClock, env: MatchEnv) -> SavePlan {
        let stage_seed = seed_of(self.scene.as_ref(), self.seed_fallback);
        let addr = match self.scene.as_ref().map(|s| s.addr.as_str()).unwrap_or("") {
            "" => self.addr_fallback.as_str(),
            addr => addr,
        };
        let addr = if addr.is_empty() { "0x0" } else { addr };
        let stamp = clock.local_stamp.replace(' ', "_").replace(':', "-");
        let file_name = format!(
            "match-{stamp}-{stage_seed}-{}.json.gz",
            addr.trim_start_matches("0x")
        );
        let phase = session_phase_of(self.status.as_ref());
        let document = MatchDocument {
            saved_at: clock.saved_at,
            started_at: self.started_at,
            ended_at: self.ended_at,
            end_reason: self.end_reason.as_str().to_string(),
            stage_seed,
            phase,
            scene: self.scene,
            net_scene: env.net_scene,
            status: self.status,
            hud_run: env.hud_run,
            records: self.records,
            rounds: env.rounds,
        };
        SavePlan {
            file_name,
            stage_seed,
            document,
        }
    }
}

/// 阶段 → 会话口径的人话（见 `LiveSession` 的注释）。
///
/// 没有战场状态 = 还没进对局（匹配到对局 / 确认本局信息 / 选策略那一屏）→ 准备阶段。
pub(crate) fn session_phase_of(status: Option<&LiveStatus>) -> String {
    let Some(st) = status else {
        return "准备阶段".to_string();
    };
    match st.state {
        0 | 1 => "准备阶段".to_string(),
        2 => "特训备战".to_string(),
        3 => "备战".to_string(),
        4 => "作战".to_string(),
        5 => "联防作战".to_string(),
        6 => "首领战".to_string(),
        7 => "结算".to_string(),
        8 => "结束".to_string(),
        9 => "暂停".to_string(),
        100 => "等待作战".to_string(),
        101 => "等待首领备战".to_string(),
        102 => "备战重开".to_string(),
        103 => "特训备战重开".to_string(),
        104 => "首领战重开".to_string(),
        n => format!("阶段{n}"),
    }
}

/// **奖杯数（由对局结束状态推断）**——PRTS「卫戍协议：盟约」奖杯表（`trophiesPerClear`，仅同盟模拟发放）。
///
/// | 通过回合 | 标准 FUNNY | 险境 NORMAL | 绝境 HARD | 终极 ABYSS |
/// |---|---|---|---|---|
/// | ≤4 | 0 | 0 | 0 | 0 |
/// | ≤8 | 1 | 1 | 1 | 1 |
/// | ≤11 | 2 | 2 | 2 | 2 |
/// | ≤13 | 2 | 3 | 3 | 3 |
/// | 14（最终攻势打完） | 3 | 4 | 5 | 6 |
/// | 隐秘核心通关 | — | 5 | 7 | 8 |
///
/// 难度取自 `modeId`（`mode_multi_funny / _normal / _hard / _abyss`）；单机、训练、未知模式不发奖杯。
/// 「通过回合数」由结算结论推（ADR-0174）：`hideWin` → 隐秘核心那档；`hideFail` / `normWin` → 14；
/// `normFail` → 13；`earlyFail` → 死在哪一回合 − 1。
///
/// 返回 `None` = 推不出来（单机 / 未知难度 / 结论缺失 / `unknown`）。
pub(crate) fn trophy_from_settle(kind: &str, round: i32, mode_id: &str) -> Option<i32> {
    let col = match mode_id {
        "mode_multi_funny" => 0usize,
        "mode_multi_normal" => 1,
        "mode_multi_hard" => 2,
        "mode_multi_abyss" => 3,
        _ => return None,
    };
    let cleared = match kind {
        "hideWin" | "hideFail" | "normWin" => 14,
        "normFail" => 13,
        "earlyFail" => (round - 1).clamp(0, 14),
        _ => return None,
    };
    let by_rounds = match cleared {
        ..=4 => 0,
        ..=8 => 1,
        ..=11 => 2,
        ..=13 => {
            if col == 0 {
                2
            } else {
                3
            }
        }
        _ => [3, 4, 5, 6][col],
    };
    if kind == "hideWin" {
        // 隐秘核心通关按难度另给一档；标准没有这一档 → 退回「14 回合」那档
        if let Some(v) = [None, Some(5), Some(7), Some(8)][col] {
            return Some(v);
        }
    }
    Some(by_rounds)
}

/// 老存档里的 `records.settle`：kind + round（`unknown` / 缺失视为没读到）。
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SettleFact {
    pub kind: String,
    pub round: i32,
}

/// 从已落盘的 `records` JSON 读结算结论（history 摘要 / 详情共用）。
pub(crate) fn settle_of_json(records: &Value) -> Option<SettleFact> {
    let settle = records.get("settle")?;
    let kind = settle.get("kind").and_then(Value::as_str).unwrap_or("");
    if kind.is_empty() || kind == "unknown" {
        return None;
    }
    Some(SettleFact {
        kind: kind.to_string(),
        round: settle
            .get("round")
            .and_then(Value::as_i64)
            .unwrap_or(0) as i32,
    })
}

/// 从已落盘的 `records` JSON 取奖杯：文件里记到的优先，否则按结算结论推断。
pub(crate) fn trophy_of_json(records: &Value, mode_id: &str) -> Option<i32> {
    if let Some(t) = records.get("trophy").and_then(Value::as_i64) {
        return Some(t as i32);
    }
    let settle = settle_of_json(records)?;
    trophy_from_settle(&settle.kind, settle.round, mode_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    use serde_json::json;

    use crate::memrounds::{RecEscape, RecPlayer, RecRound, RecTitle};

    fn data_records() -> Records {
        Records {
            escapes: vec![RecEscape {
                round: 1,
                owner: 1,
                enemy: "enemy_x".into(),
                token: false,
                inst: 1,
            }],
            ..Default::default()
        }
    }

    fn input(records: &Records) -> DecisionInput<'_> {
        DecisionInput {
            records,
            scene: None,
            status: None,
            started_at: 100,
            ended_at: 200,
            seed_fallback: 42,
            addr_fallback: "0xABC",
            end_reason: EndReason::Settle,
            saved_in_memory: None,
            saved_on_disk: None,
        }
    }

    fn env() -> MatchEnv {
        MatchEnv {
            net_scene: Some(NetScene::default()),
            hud_run: json!({ "bossId": "boss_1" }),
            rounds: BTreeMap::from([(
                1u32,
                vec![LiveRound {
                    key: "enemy_x".into(),
                    count: 1,
                    action: 0,
                    kind: 4,
                }],
            )]),
        }
    }

    fn clock() -> SaveClock {
        SaveClock {
            saved_at: 300,
            local_stamp: "2026-12-15 20:00:00".into(),
        }
    }

    fn plan_of(input: DecisionInput<'_>) -> SavePlan {
        match observe(input) {
            Verdict::Save(draft) => draft.plan(clock(), env()),
            other => panic!("预期可写，拿到 {other:?}"),
        }
    }

    #[test]
    fn 未结束不落盘() {
        let rec = data_records();
        let mut i = input(&rec);
        i.ended_at = 0;
        assert!(matches!(observe(i), Verdict::Nothing(Why::NotEnded)));
    }

    #[test]
    fn 空记录不落盘() {
        assert!(matches!(
            observe(input(&Records::default())),
            Verdict::Nothing(Why::Empty)
        ));
        // 只有昵称 / 策略、没有回合也没有漏怪明细 → 同样算空
        let names_only = Records {
            players: vec![RecPlayer::default()],
            ..Default::default()
        };
        assert!(matches!(
            observe(input(&names_only)),
            Verdict::Nothing(Why::Empty)
        ));
        // 有玩家回合就算有数据
        let with_round = Records {
            players: vec![RecPlayer {
                rounds: vec![RecRound::default()],
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!(matches!(observe(input(&with_round)), Verdict::Save(_)));
    }

    #[test]
    fn 内存已有路径优先于空记录() {
        let rec = Records::default();
        let mut i = input(&rec);
        i.saved_in_memory = Some("matches/a.json");
        assert!(
            matches!(observe(i), Verdict::AlreadySaved(p) if p == "matches/a.json"),
            "内存已有路径时不再检查空记录"
        );
    }

    #[test]
    fn 磁盘索引已有且记录非空时直接采用() {
        let rec = data_records();
        let mut i = input(&rec);
        i.saved_on_disk = Some("matches/b.json");
        assert!(matches!(
            observe(i),
            Verdict::AlreadySaved(p) if p == "matches/b.json"
        ));
        // 顺序当前口径：空记录在磁盘索引之前
        let empty = Records::default();
        let mut i = input(&empty);
        i.saved_on_disk = Some("matches/b.json");
        assert!(matches!(observe(i), Verdict::Nothing(Why::Empty)));
    }

    #[test]
    fn 文件名用本地时间_seed_与场景地址() {
        let rec = data_records();
        let plan = plan_of(input(&rec));
        assert_eq!(plan.file_name, "match-2026-12-15_20-00-00-42-ABC.json.gz");
        assert_eq!(plan.stage_seed, 42);

        // scene 的 seed / addr 优先；seed = 0 才退到 fallback
        let scene = LiveScene {
            stage_seed: 0,
            addr: "0xDEAD".into(),
            ..Default::default()
        };
        let mut i = input(&rec);
        i.scene = Some(&scene);
        let plan = plan_of(i);
        assert_eq!(plan.file_name, "match-2026-12-15_20-00-00-42-DEAD.json.gz");

        let scene = LiveScene {
            stage_seed: 99,
            addr: "0xBEEF".into(),
            ..Default::default()
        };
        let mut i = input(&rec);
        i.scene = Some(&scene);
        let plan = plan_of(i);
        assert_eq!(plan.file_name, "match-2026-12-15_20-00-00-99-BEEF.json.gz");
    }

    #[test]
    fn 文件名地址三重兜底() {
        let rec = data_records();
        let mut i = input(&rec);
        i.addr_fallback = "";
        let plan = plan_of(i);
        assert_eq!(plan.file_name, "match-2026-12-15_20-00-00-42-0.json.gz");
    }

    #[test]
    fn 对局文件键名与强类型内容() {
        let rec = data_records();
        let status = LiveStatus {
            state: 7,
            ..Default::default()
        };
        let mut i = input(&rec);
        i.status = Some(&status);
        let mut draft = match observe(i) {
            Verdict::Save(d) => d,
            other => panic!("预期可写，拿到 {other:?}"),
        };
        draft.records.titles = vec![RecTitle {
            owner: 1,
            uid: "u1".into(),
            pic: "comment_icon_1_0".into(),
        }];
        let plan = draft.plan(clock(), env());
        let v = serde_json::to_value(&plan.document).unwrap();
        assert_eq!(v["savedAt"], 300);
        assert_eq!(v["startedAt"], 100);
        assert_eq!(v["endedAt"], 200);
        assert_eq!(v["endReason"], "settle");
        assert_eq!(v["stageSeed"], 42);
        assert_eq!(v["phase"], "结算");
        assert!(v.get("scene").is_some());
        assert!(v.get("netScene").is_some());
        assert!(v.get("status").is_some());
        assert_eq!(v["hudRun"]["bossId"], "boss_1");
        assert_eq!(v["records"]["titles"][0]["pic"], "comment_icon_1_0");
        assert_eq!(v["rounds"]["1"][0]["key"], "enemy_x");
    }

    #[test]
    fn 中途退出的_end_reason_是_abandoned() {
        let rec = data_records();
        let mut i = input(&rec);
        i.end_reason = EndReason::Abandoned;
        let plan = plan_of(i);
        assert_eq!(
            serde_json::to_value(&plan.document).unwrap()["endReason"],
            "abandoned"
        );
    }

    #[test]
    fn 结算结论与奖杯从记录_json_派生() {
        let records = json!({
            "trophy": null,
            "settle": { "round": 14, "kind": "normFail", "bosses": [] }
        });
        let settle = settle_of_json(&records).expect("settle");
        assert_eq!(settle.kind, "normFail");
        assert_eq!(settle.round, 14);
        assert_eq!(
            trophy_of_json(&records, "mode_multi_abyss"),
            Some(3)
        );
        // 已存奖杯优先
        let stored = json!({ "trophy": 8, "settle": { "kind": "hideWin", "round": 15 } });
        assert_eq!(trophy_of_json(&stored, "mode_multi_abyss"), Some(8));
        // unknown / 缺失不推
        let unknown = json!({ "trophy": null, "settle": { "kind": "unknown", "round": 14 } });
        assert!(settle_of_json(&unknown).is_none());
        assert_eq!(trophy_of_json(&unknown, "mode_multi_abyss"), None);
        assert!(settle_of_json(&json!({})).is_none());
    }

    #[test]
    fn 奖杯表按结束状态推() {
        use super::trophy_from_settle as f;
        // 通过回合数档（终极 / 绝境 / 险境 / 标准）
        assert_eq!(f("earlyFail", 4, "mode_multi_abyss"), Some(0), "R4 没通过 → 0");
        assert_eq!(f("earlyFail", 5, "mode_multi_abyss"), Some(0), "通过 4 回合 → 0");
        assert_eq!(f("earlyFail", 9, "mode_multi_abyss"), Some(1), "通过 8 回合 → 1");
        assert_eq!(f("earlyFail", 12, "mode_multi_abyss"), Some(2), "通过 11 回合 → 2");
        assert_eq!(f("earlyFail", 14, "mode_multi_abyss"), Some(3), "通过 13 回合 → 3");
        assert_eq!(f("normFail", 14, "mode_multi_abyss"), Some(3), "R14 最终攻势失败");
        assert_eq!(f("normFail", 14, "mode_multi_funny"), Some(2), "标准同档只要 2");
        assert_eq!(f("normWin", 14, "mode_multi_abyss"), Some(6), "R14 通过 → 6");
        assert_eq!(f("hideFail", 15, "mode_multi_abyss"), Some(6), "隐秘核心没打过");
        assert_eq!(f("hideFail", 15, "mode_multi_hard"), Some(5));
        assert_eq!(f("hideFail", 15, "mode_multi_normal"), Some(4));
        assert_eq!(f("hideFail", 15, "mode_multi_funny"), Some(3));
        // 隐秘核心通关另给一档（标准没有这一档 → 退回 14 回合那档）
        assert_eq!(f("hideWin", 15, "mode_multi_abyss"), Some(8));
        assert_eq!(f("hideWin", 15, "mode_multi_hard"), Some(7));
        assert_eq!(f("hideWin", 15, "mode_multi_normal"), Some(5));
        assert_eq!(f("hideWin", 15, "mode_multi_funny"), Some(3));
        // 不发奖杯 / 推不出来的
        assert_eq!(f("hideWin", 15, "mode_single_15"), None, "单机不发");
        assert_eq!(f("hideWin", 15, "mode_training_2"), None);
        assert_eq!(f("unknown", 14, "mode_multi_abyss"), None);
    }
}
