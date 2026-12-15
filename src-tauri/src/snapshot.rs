//! `Snapshot` 的生命周期转换与排期冻结（ADR-0213）。
//!
//! 这里拥有两类决定：
//!   - 一局开始 / 结束 / 清场 / 停止时，`Snapshot` 的哪些字段保留、哪些清空；
//!   - `rounds` 何时由 `LoadingReadyUp` 整局表冻结、当前回合权威行怎么覆盖。
//!
//! 调用点只发一个事件，不再各自手写字段清单。转换函数消费旧 `Snapshot`、返回新
//! `Snapshot`，测试直接喂一份填满的旧状态看结果。

use crate::memrounds::Snapshot;

/// 清掉「这一局的运行时」。
///
/// 这份字段表是唯一的：新增一个属于本局的字段，加在这里，所有转换一起生效。
/// `lobby_players` 不算：那是进对局前的旁路数据，等待分支刚写完它，不能在这里抹掉。
/// `pid` / `running` / `phase` / `error` / `note` / `scanned_ms` 由每个转换按事件决定。
fn clear_match_runtime(s: &mut Snapshot, keep_session: bool) {
    s.rounds.clear();
    s.rounds_seed = 0;
    s.rounds_frozen = false;
    s.status = None;
    s.scene = None;
    s.bounty = None;
    s.battlefield = None;
    s.records = None;
    if !keep_session {
        s.session = None;
    }
    s.enemy_stats.clear();
    s.enemy_stats_round = None;
    s.enemy_stats_at = 0;
    s.class_addr = None;
    s.status_addr = 0;
    s.center_addr = 0;
}

/// 换局：抓到新一局的 300，强制开扫（`start(force = true)`）。
///
/// 上一局的整份运行时都作废 —— 包括 `scene` / `records` / `session`，新局对象建出来
/// 之前看板宁可空着，也不显示上一局的东西。
pub(crate) fn new_match(mut s: Snapshot, elevated: bool) -> Snapshot {
    clear_match_runtime(&mut s, false);
    s.running = true;
    s.elevated = elevated;
    s.error = None;
    s.note = None;
    // phase 不在清场字段里：空 phase 补 idle；已有 phase（如 done）留给 worker 下一拍覆盖。
    if s.phase.is_empty() {
        s.phase = "idle".into();
    }
    s
}

/// 构建指纹不一致，拒绝开扫（`start` 的版本闸）。
pub(crate) fn build_blocked(mut s: Snapshot, elevated: bool, detail: String) -> Snapshot {
    clear_match_runtime(&mut s, false);
    s.running = false;
    s.elevated = elevated;
    s.phase = "build".into();
    s.error = Some(detail);
    s.note = None;
    s
}

/// 本局收尾：正常结算 / 中途退出 / 扫到已经落盘的那一局。
///
/// 三者只差一句 `note` 和一个可选的 `scanned_ms`；`ended_seq` 只在这里加一次。
/// `session` 保留（正常结算的 note 要用它的落盘路径，已结束会话也继续可见）。
pub(crate) fn finished(mut s: Snapshot, note: String, scanned_ms: Option<u64>) -> Snapshot {
    clear_match_runtime(&mut s, true);
    s.running = false;
    s.phase = "done".into();
    s.ended_seq = s.ended_seq.saturating_add(1);
    if let Some(ms) = scanned_ms {
        s.scanned_ms = ms;
    }
    s.note = Some(note);
    s
}

/// 找不到游戏进程：游戏没开 / 已退出。
///
/// 这里也清 `records`、`session` 与 debug 采样 —— 留着就是上一局的状态。
/// `pid` 置空；`running` 不在这里改（扫描线程还要继续退避重试）。
pub(crate) fn no_process(mut s: Snapshot, note: String) -> Snapshot {
    clear_match_runtime(&mut s, false);
    s.phase = "idle".into();
    s.pid = None;
    s.error = None;
    s.note = Some(note);
    s
}

/// 还没读到本局身份（大厅 / 选策略 / 对象重建中），清屏等待下一拍。
pub(crate) fn waiting(mut s: Snapshot, note: String, scanned_ms: u64) -> Snapshot {
    clear_match_runtime(&mut s, false);
    s.phase = "idle".into();
    s.scanned_ms = scanned_ms;
    s.note = Some(note);
    s
}

/// 显式停止（ADR-0052）：保留上一份排期与数据，只改运行状态和提示。
pub(crate) fn stopped(mut s: Snapshot) -> Snapshot {
    s.running = false;
    if s.phase != "error" {
        s.phase = "idle".into();
        s.note = Some("内存扫描已停止（地址还在，不会重扫 5 GB；下一局抓到 300 会自动重开）".into());
    }
    s
}

// ---------------------------------------------------------------------------
// 排期冻结 / 当前回合权威行覆盖（ADR-0208 / ADR-0209）
// ---------------------------------------------------------------------------

/// `LoadingReadyUp` 整局表是否仍属于这一局。
///
/// seed 只用来判换局（0 = 这一拍没读到，不算换局）；表的身份由 `try_lru_schedule`
/// 用当前回合权威行校验，不靠 seed。
#[cfg(target_os = "windows")]
pub(crate) fn frozen_for(s: &Snapshot, new_seed: i32) -> bool {
    s.rounds_frozen && (new_seed == 0 || s.rounds_seed == 0 || s.rounds_seed == new_seed)
}

/// poll 排期这一拍的输入（ADR-0208 / ADR-0209）。
#[cfg(target_os = "windows")]
pub(crate) struct ScheduleTick<'a> {
    /// 这一拍读到的 `SceneGameData.stageSeed`（0 = 没读到）。
    pub seed: i32,
    /// 这一拍刚拿到的 `LoadingReadyUp` 整局表；没拿到 / 已冻结 = None。
    pub lru: Option<&'a std::collections::BTreeMap<u32, Vec<crate::memrounds::LiveRound>>>,
    /// 当前回合服务端权威行。
    pub auth: &'a [crate::memrounds::LiveRound],
    /// 当前回合号（0 / 越界 = 不收权威行）。
    pub round: i32,
}

/// 把这一拍的排期并进 `Snapshot`，返回新的整份快照。
///
/// 顺序（与 ADR-0208 的生产口径逐条对应）：
///   1. seed 变了（两边都非 0 且不同）→ 解除冻结，旧表在下一条清掉；
///   2. 拿到整局表 → 整份替换并冻结；
///   3. 没整局表且未冻结 → 只留当前回合权威行（先清表）；
///   4. 冻结后 / 未冻结都只允许当前回合权威行覆盖**这一回合**，别的回合不动。
#[cfg(target_os = "windows")]
pub(crate) fn apply_schedule(mut s: Snapshot, tick: ScheduleTick<'_>) -> Snapshot {
    use crate::memrounds::{display_round_of, dominant_round_kind, union_round_rows};

    let ScheduleTick {
        seed: new_seed,
        lru,
        auth,
        round: cur_round,
    } = tick;
    // 换局就解除整局表冻结（seed 0 / 旧的 seed 0 不算换局）。
    if !frozen_for(&s, new_seed) {
        s.rounds_frozen = false;
    }
    if let Some(lru) = lru {
        s.rounds = lru.clone();
        if new_seed != 0 {
            s.rounds_seed = new_seed;
        }
        s.rounds_frozen = true;
    } else if !s.rounds_frozen {
        s.rounds.clear();
        if (1..=15).contains(&cur_round) && !auth.is_empty() {
            let kind = dominant_round_kind(auth);
            let rows = union_round_rows(&[], auth, kind);
            if !rows.is_empty() {
                s.rounds.insert(cur_round as u32, rows);
            }
        }
        if new_seed != 0 {
            s.rounds_seed = new_seed;
        }
    } else if new_seed != 0 {
        s.rounds_seed = new_seed;
    }
    // 当前回合一律以服务端权威行为准（只改这一回合，别的回合不动）。
    if (1..=15).contains(&cur_round) && !auth.is_empty() {
        let r = cur_round as u32;
        let want = display_round_of(auth);
        let have = s
            .rounds
            .get(&r)
            .map(|v| display_round_of(v))
            .unwrap_or_default();
        if want != have {
            let kind = dominant_round_kind(auth).or_else(|| {
                dominant_round_kind(s.rounds.get(&r).map(|v| v.as_slice()).unwrap_or(&[]))
            });
            let rows = union_round_rows(&[], auth, kind);
            if !rows.is_empty() {
                s.rounds.insert(r, rows);
            }
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::collections::BTreeMap;

    use crate::memrounds::{
        LiveBounty, LiveEnemyStat, LiveLobbyPlayer, LiveRound, LiveScene, LiveSession, LiveStatus,
        Records, SeasonCheck,
    };

    fn row(key: &str, count: i32, action: i32, kind: i32) -> LiveRound {
        LiveRound {
            key: key.into(),
            count,
            action,
            kind,
        }
    }

    /// 一份每个字段都有值的快照：断言「清掉 / 留下」时不用关心默认值。
    fn full_snapshot() -> Snapshot {
        Snapshot {
            phase: "idle".into(),
            running: true,
            elevated: true,
            pid: Some(4242),
            class_addr: Some("0x1000".into()),
            status_addr: 0x2000,
            center_addr: 0x3000,
            scanned_ms: 777,
            rounds: BTreeMap::from([(4, vec![row("enemy_old", 1, 0, 4)])]),
            rounds_seed: 123,
            rounds_frozen: true,
            status: Some(LiveStatus {
                state: 4,
                round: 4,
                ..Default::default()
            }),
            scene: Some(LiveScene {
                stage_seed: 123,
                ..Default::default()
            }),
            bounty: Some(LiveBounty::default()),
            battlefield: Some("03".into()),
            records: Some(Records::default()),
            session: Some(LiveSession {
                started_at: 10,
                ended_at: 20,
                phase: "结算".into(),
                saved: Some("match.json".into()),
                seed: 123,
            }),
            season: SeasonCheck::default(),
            enemy_stats: vec![LiveEnemyStat::default()],
            enemy_stats_round: Some(4),
            enemy_stats_at: 999,
            lobby_players: vec![LiveLobbyPlayer::default()],
            ended_seq: 5,
            error: Some("旧错误".into()),
            note: Some("旧备注".into()),
        }
    }

    fn assert_runtime_cleared(s: &Snapshot) {
        assert!(s.rounds.is_empty(), "rounds 没清");
        assert_eq!(s.rounds_seed, 0, "rounds_seed 没清");
        assert!(!s.rounds_frozen, "rounds_frozen 没清");
        assert!(s.status.is_none(), "status 没清");
        assert!(s.scene.is_none(), "scene 没清");
        assert!(s.bounty.is_none(), "bounty 没清");
        assert!(s.battlefield.is_none(), "battlefield 没清");
        assert!(s.records.is_none(), "records 没清");
        assert!(s.enemy_stats.is_empty(), "enemy_stats 没清");
        assert!(s.enemy_stats_round.is_none(), "enemy_stats_round 没清");
        assert_eq!(s.enemy_stats_at, 0, "enemy_stats_at 没清");
        assert!(s.class_addr.is_none(), "class_addr 没清");
        assert_eq!(s.status_addr, 0, "status_addr 没清");
        assert_eq!(s.center_addr, 0, "center_addr 没清");
    }

    #[test]
    fn 新局清空整份对局运行时并保留大厅旁路() {
        let before = full_snapshot();
        let out = new_match(before.clone(), false);
        assert_runtime_cleared(&out);
        assert!(out.session.is_none(), "新局不该留上一局的 session");
        assert_eq!(out.phase, "idle");
        assert!(out.running, "新局要把扫描线程标成在跑");
        assert!(!out.elevated);
        assert!(out.error.is_none());
        assert!(out.note.is_none());
        // 不是对局运行时的字段保持原样。
        assert_eq!(out.pid, before.pid);
        assert_eq!(out.scanned_ms, before.scanned_ms);
        assert_eq!(out.lobby_players, before.lobby_players);
        assert_eq!(out.ended_seq, before.ended_seq);
    }

    #[test]
    fn 构建拒绝清空运行时报错并停在build() {
        let before = full_snapshot();
        let out = build_blocked(before.clone(), false, "指纹不一致".into());
        assert_runtime_cleared(&out);
        assert!(out.session.is_none());
        assert!(!out.running);
        assert!(!out.elevated);
        assert_eq!(out.phase, "build");
        assert_eq!(out.error.as_deref(), Some("指纹不一致"));
        assert!(out.note.is_none());
        assert_eq!(out.pid, before.pid);
        assert_eq!(out.scanned_ms, before.scanned_ms);
        assert_eq!(out.lobby_players, before.lobby_players);
        assert_eq!(out.ended_seq, before.ended_seq);
    }

    #[test]
    fn 收工只加一次结束序号并保留session() {
        let before = full_snapshot();
        let out = finished(before.clone(), "本局已结算".into(), None);
        assert_runtime_cleared(&out);
        assert_eq!(out.session, before.session, "收工要保留会话（note / 已结束会话）");
        assert_eq!(out.phase, "done");
        assert!(!out.running);
        assert_eq!(out.ended_seq, before.ended_seq + 1);
        assert_eq!(out.scanned_ms, before.scanned_ms, "普通结算不写 scanned_ms");
        assert_eq!(out.note.as_deref(), Some("本局已结算"));
        assert_eq!(out.pid, before.pid);
        assert_eq!(out.lobby_players, before.lobby_players);
    }

    #[test]
    fn 收工可以带上本次扫描耗时() {
        let out = finished(full_snapshot(), "已落盘".into(), Some(1234));
        assert_eq!(out.scanned_ms, 1234);
        assert_eq!(out.ended_seq, 6);
    }

    #[test]
    fn 无进程清掉records与session但保留大厅数据() {
        let before = full_snapshot();
        let out = no_process(before.clone(), "没找到 Arknights.exe".into());
        assert_runtime_cleared(&out);
        assert!(out.session.is_none());
        assert!(out.pid.is_none());
        assert_eq!(out.phase, "idle");
        assert!(out.error.is_none());
        assert_eq!(out.note.as_deref(), Some("没找到 Arknights.exe"));
        assert!(out.running, "这里不改 running（扫描线程还要退避重试）");
        assert_eq!(out.lobby_players, before.lobby_players);
        assert_eq!(out.ended_seq, before.ended_seq);
    }

    #[test]
    fn 等待本局清空运行时报扫描耗时但留大厅() {
        let before = full_snapshot();
        let out = waiting(before.clone(), "还没读到本局数据".into(), 321);
        assert_runtime_cleared(&out);
        assert!(out.session.is_none());
        assert_eq!(out.phase, "idle");
        assert_eq!(out.scanned_ms, 321);
        assert_eq!(out.note.as_deref(), Some("还没读到本局数据"));
        assert!(out.running, "等待重试时扫描线程仍在跑");
        assert_eq!(out.pid, before.pid);
        assert_eq!(out.lobby_players, before.lobby_players);
        assert_eq!(out.ended_seq, before.ended_seq);
    }

    #[test]
    fn 停止保留整份对局状态() {
        let before = full_snapshot();
        let out = stopped(before.clone());
        assert_eq!(out.rounds, before.rounds);
        assert_eq!(out.rounds_seed, before.rounds_seed);
        assert!(out.rounds_frozen);
        assert_eq!(out.status, before.status);
        assert_eq!(out.scene, before.scene);
        assert_eq!(out.records, before.records);
        assert_eq!(out.session, before.session);
        assert_eq!(out.enemy_stats_at, before.enemy_stats_at);
        assert_eq!(out.class_addr, before.class_addr);
        assert_eq!(out.ended_seq, before.ended_seq);
        assert!(!out.running);
        assert_eq!(out.phase, "idle");
        assert!(out.note.as_deref().unwrap_or_default().contains("内存扫描已停止"));
    }

    #[test]
    fn 停止不动error阶段() {
        let mut before = full_snapshot();
        before.phase = "error".into();
        before.note = Some("出错了".into());
        let out = stopped(before.clone());
        assert!(!out.running);
        assert_eq!(out.phase, "error");
        assert_eq!(out.note, before.note);
        assert_eq!(out.rounds, before.rounds);
    }

    #[cfg(target_os = "windows")]
    mod schedule {
        use super::*;

        fn tick<'a>(
            seed: i32,
            lru: Option<&'a BTreeMap<u32, Vec<LiveRound>>>,
            auth: &'a [LiveRound],
            round: i32,
        ) -> ScheduleTick<'a> {
            ScheduleTick {
                seed,
                lru,
                auth,
                round,
            }
        }

        fn schedule_snapshot(frozen: bool, seed: i32) -> Snapshot {
            let mut s = full_snapshot();
            s.rounds = BTreeMap::from([
                (1, vec![row("enemy_r1_old", 1, 0, 4)]),
                (2, vec![row("enemy_r2_old", 1, 0, 4)]),
            ]);
            s.rounds_seed = seed;
            s.rounds_frozen = frozen;
            s
        }

        #[test]
        fn 未冻结时只留当前回合权威行() {
            let s = schedule_snapshot(false, 7);
            let auth = vec![row("enemy_auth", 2, 0, 4)];
            let out = apply_schedule(s, tick(7, None, &auth, 2));
            assert!(!out.rounds_frozen);
            assert_eq!(out.rounds.len(), 1, "未冻结不能留着旧回合：{:?}", out.rounds);
            assert_eq!(out.rounds.get(&2).unwrap()[0].key, "enemy_auth");
            assert_eq!(out.rounds_seed, 7);
        }

        #[test]
        fn 换局清掉旧表并解除冻结() {
            let s = schedule_snapshot(true, 7);
            let auth = vec![row("enemy_new", 3, 0, 4)];
            let out = apply_schedule(s, tick(8, None, &auth, 1));
            assert!(!out.rounds_frozen);
            assert_eq!(out.rounds_seed, 8);
            assert_eq!(out.rounds.len(), 1, "旧局的表必须整份消失：{:?}", out.rounds);
            assert_eq!(out.rounds.get(&1).unwrap()[0].key, "enemy_new");
        }

        #[test]
        fn 整局表定稿冻结并只把当前回合换成权威行() {
            let s = schedule_snapshot(false, 7);
            let lru = BTreeMap::from([
                (1, vec![row("enemy_lru_r1", 1, 0, 4)]),
                (2, vec![row("enemy_lru_r2", 1, 0, 4)]),
            ]);
            let auth = vec![row("enemy_auth", 2, 0, 4)];
            let out = apply_schedule(s, tick(7, Some(&lru), &auth, 2));
            assert!(out.rounds_frozen, "整局表一拿到就冻结");
            assert_eq!(out.rounds_seed, 7);
            assert_eq!(out.rounds.get(&1).unwrap()[0].key, "enemy_lru_r1");
            assert_eq!(
                out.rounds.get(&2).unwrap()[0].key,
                "enemy_auth",
                "当前回合以权威行为准"
            );
        }

        #[test]
        fn 冻结后只改当前回合别的回合不动() {
            let s = schedule_snapshot(true, 7);
            let auth = vec![row("enemy_auth", 2, 0, 4)];
            let out = apply_schedule(s, tick(7, None, &auth, 2));
            assert!(out.rounds_frozen);
            assert_eq!(
                out.rounds.get(&1).unwrap()[0].key,
                "enemy_r1_old",
                "R1 不属于当前回合，不能动"
            );
            assert_eq!(out.rounds.get(&2).unwrap()[0].key, "enemy_auth");
        }

        #[test]
        fn seed为零不解除冻结也不清表() {
            let s = schedule_snapshot(true, 7);
            let out = apply_schedule(s.clone(), tick(0, None, &[], 0));
            assert!(out.rounds_frozen);
            assert_eq!(out.rounds_seed, 7);
            assert_eq!(out.rounds, s.rounds);
        }

        #[test]
        fn 冻结判定按换局水位线() {
            let s = schedule_snapshot(true, 7);
            assert!(frozen_for(&s, 0), "这一拍没读到 seed 不算换局");
            assert!(frozen_for(&s, 7), "同一局保持冻结");
            assert!(!frozen_for(&s, 8), "换局就该解除冻结");
        }
    }
}
