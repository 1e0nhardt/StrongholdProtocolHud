// 这个模块是从面板整块搬来的引擎，里面有一批**只在排查时手动调用**的探测 / 转储函数
// （`probe_*` / `dump_*` 的底层，命令表里只注册了其中几条）。保留它们是为了下次游戏内存结构
// 变动时能现场取证 —— 所以对「没人调用」单独放行；真正的逻辑错误仍会以其它 warning 出现。
#![allow(dead_code)]
//! 网络旁路：从本机网卡**实时**读 TCP，解出服务端下发的「开局常量」（`300 AllStateSyncDn`）。
//!
//! ## 为什么走网络
//!
//! **匹配成功那一刻**下发的 `300`（约 36 KB；`sceneDetail.state = 1` 载入中，比进对局早约 60 秒）一次性给全本局身份：模式 / 战场 / 首领 / 隐秘核心 / 种子 /
//! 10 条禁用盟约 / 4 名玩家（昵称 + 策略 `bandId` + 每人 10 条禁用干员的 `chessIdentifier`）/
//! 本局 3 类特训。而内存里这批数据散在好几个对象上，禁用干员干脆没有直接字段（HUD 之前只能
//! 让用户看屏幕、点「识别」去 OCR 猜）。服务端一直在发，所以直接读网络更准也更省事。
//!
//! 协议事实与取证见 `docs/research/卫戍协议_协议与抓包实证.md`：明文 TCP（2026-12-02 起对局端口
//! `6100`，此前 `6101`），帧格式 `[u32 BE 体长][u32 BE 消息号][体]`。
//!
//! ## 怎么读（为什么不用 pktmon）
//!
//! 三条路都试过（2026-11-27）：
//!   · `pktmon start -m real-time` —— 只打印 tcpdump 风格的**摘要**（IP/端口/seq），**没有
//!     payload**，解不了协议；
//!   · `pktmon start -f x.etl` —— ETL 预分配 16 MiB 且**停止时才刷盘**，抓包过程中读到的
//!     副本 `etl2pcap` 出 0 个包；
//!   · Windows **raw socket + `SIO_RCVALL`** —— 实测能拿到完整 payload（`IMAGE` 能读到
//!     `HEAD / HTTP/1.1`），**零驱动、只要管理员**，和 pktmon 同一权限级别。
//!
//! 所以用第三条。代价：只看得到本机收发的包（够用 —— 游戏就在本机）。
//!
//! ## 边界
//!
//! **只读**：不伪造上行、不改包、不阻断。与内存读（ADR-0042）同一条线。
//! 伪造 `315`（刷新商店）/ `317`（买棋）是改游戏，性质完全不同，这里不做。

use std::collections::{HashMap, VecDeque};
#[cfg(target_os = "windows")]
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

#[cfg(target_os = "windows")]
use windows_sys::Win32::Networking::WinSock;

/// 对局连接的服务端端口（HUD 只关心这一条）。
///
/// **2026-12-02 复测：2.8.01 起整局走 `6100`** —— 一局 49 分钟里 `6101` 一个包都没有，
/// `106.14.85.89:6100` 那条连接在对局结束那一刻（14:02:12）才断。旧版是 `6101`。
/// 两个都收（见 [`GAME_PORTS`]），免得服务端再挪一次又整局抓空。
pub const GAME_PORT: u16 = 6100;
/// 认作「对局服」的端口集合：现行 `6100` + 旧版 `6101`。
pub const GAME_PORTS: [u16; 2] = [6100, 6101];
/// 匹配服端口（选策略 / 选人那一屏）。`802` 走这里，比 `300` 早几分钟。
pub const MATCH_PORTS: [u16; 2] = [6000, 6001];
/// 本局 3 类特训的**全部候选名**（与旧采集端的 `ENEMY_TYPE_NAMES` 同一份）。
///
/// 一局只抽 3 类，但候选有 8 种 —— 实机见过 `INVISIBLE / REFLECTION / FLY` 这一组，
/// 所以这里不能只列 `ELEMENT / TIMES / REBORN`。
const ENEMY_TYPE_NAMES: [&str; 8] = [
    "ELEMENT",
    "TIMES",
    "REBORN",
    "FLY",
    "INVISIBLE",
    "CRITIC",
    "REFLECTION",
    "DOT",
];
/// 单帧体的上限（防脏数据把内存吃干净；正常最大是 `300` 的 ~36 KB）。
const MAX_BODY: usize = 0x40_0000;
/// `300` 的消息号。
const ID_ALL_STATE_SYNC: u32 = 300;
/// `302 ChangeStatusDn`（悬赏 / 机变那一屏，ADR-0061）
const ID_CHANGE_STATUS: u32 = 302;
/// `332 SpPreparationPickDn`（谁选了第几张）
const ID_SP_PICK: u32 = 332;
/// `337 SelfBattleEnemyEscapeUp`（自己作战漏怪）
const ID_SELF_ESCAPE: u32 = 337;
/// `369` 联防漏怪
const ID_COOP_ESCAPE: u32 = 369;
/// `367 HelpBattleKillEnemyUp`（联防击杀）
const ID_COOP_KILL: u32 = 367;

/// `323 UseEquipUp`（本机玩家把道具装到干员身上）：对局记录 `itemUses` 的唯一来源。
const ID_USE_EQUIP: u32 = 323;
/// `306 PreparationStatusDn`（下行）：自己的备战状态（含商店）；商店流水的日常来源。
const ID_PREP_STATUS_DN: u32 = 306;
/// `354 AutoChessScenePreparationStatusResp`（下行）：买棋的回包，带成功 / 失败与新状态。
const ID_PREP_STATUS_RESP: u32 = 354;
/// `317 ShopBuyChessUp`（本机上行）：买棋请求（槽位 + 是否特殊商品）。
const ID_SHOP_BUY: u32 = 317;
/// `315 ShopRefreshUp`（本机上行，空体）：发过刷新、还没等到新 store 时，旧状态不能用来配槽位。
const ID_SHOP_REFRESH: u32 = 315;
/// `325 DestroyChessUp`（本机上行）：卖干员 / 销毁装备（实例 + 棋子类型）。
const ID_DESTROY_CHESS: u32 = 325;

/// 这几种上行帧都追加进 `leaks.jsonl`：`337` 自战漏怪 / `369` 联防漏怪 / `367` 联防击杀。
fn is_leak_frame(id: u32) -> bool {
    matches!(id, ID_SELF_ESCAPE | ID_COOP_ESCAPE | ID_COOP_KILL)
}

/// 一条本机「把道具装到干员身上」事件（上行 323 `UseEquipUp` 的解码结果）。
///
/// 正文（大端）：`charChessInstId:i32` 目标干员实例 · `equipChessInstId:i32` 道具实例 ·
/// `isChangeEquip:u8` 是否换装 · `unloadInstId:i32` 被卸下的装备实例（-1 = 没有）。
/// 这是**本机玩家**的动作（上行）；其他玩家没有对应事件。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ItemUseEvent {
    /// 收到帧的毫秒时间（`now_millis`）
    pub ms: u64,
    /// 目标干员实例（`charChessInstId`）
    pub char_inst: i32,
    /// 道具实例（`equipChessInstId`）
    pub equip_inst: i32,
    /// 是否换装（`isChangeEquip`）
    pub is_change: bool,
    /// 被卸下的装备实例（`unloadInstId`；-1 = 没有）
    pub unload_inst: i32,
}

/// 323 事件队列：抓包线程写、对局记录本每拍取走。
///
/// 为什么不落盘：记录本和抓包在同一进程，只是两条线程；一局的 323 只有几十条，
/// 内存队列就够，而且 `Records.itemUses` 才是落盘的唯一出口（由 `RecBook` 决定归哪一局）。
static ITEM_USE_EVENTS: Mutex<Vec<ItemUseEvent>> = Mutex::new(Vec::new());

/// 队列上限（兜底：长期不开扫描时别无限涨；真超了丢最旧的一条）。
const ITEM_USE_QUEUE_MAX: usize = 4096;

/// 把一帧 323 解出来的事件放进队列。解不开就丢（不是本局该用的东西，不猜）。
fn on_use_equip(body: &[u8]) {
    let Ok(ev) = decode_use_equip(body) else { return };
    let mut g = ITEM_USE_EVENTS.lock().unwrap_or_else(|e| e.into_inner());
    if g.len() >= ITEM_USE_QUEUE_MAX {
        let drop = g.len() - ITEM_USE_QUEUE_MAX + 1;
        g.drain(..drop);
    }
    g.push(ev);
}

/// 解 `323 UseEquipUp`：`i32 目标干员实例 · i32 道具实例 · u8 是否换装 · i32 卸下实例`。
fn decode_use_equip(body: &[u8]) -> Result<ItemUseEvent, String> {
    let mut r = R::new(body);
    let char_inst = r.i32()?;
    let equip_inst = r.i32()?;
    let is_change = r.u8()? != 0;
    let unload_inst = r.i32()?;
    Ok(ItemUseEvent {
        ms: now_millis(),
        char_inst,
        equip_inst,
        is_change,
        unload_inst,
    })
}

/// 取走队列里攒下的 323 事件（对局记录本每拍调一次）。
pub fn take_item_uses() -> Vec<ItemUseEvent> {
    let mut g = ITEM_USE_EVENTS.lock().unwrap_or_else(|e| e.into_inner());
    std::mem::take(&mut *g)
}

/// 换局时清掉上一局残留的事件（新一局从空队列开始）。
pub fn clear_item_uses() {
    let mut g = ITEM_USE_EVENTS.lock().unwrap_or_else(|e| e.into_inner());
    g.clear();
}

// ---------------------------------------------------------------------------
// 商店流水（ADR-0232）
//
// 商店货物是服务端下发的：`306 PreparationStatusDn` 的 `store`（`354` 的回包也带同一份）
// 给当前这一版的全部货位 + `refreshSeq`；`317 ShopBuyChessUp` 只有被点的槽位，
// 要靠**买之前**那一版货物才能把槽位翻成棋子 / 价格；`325 DestroyChessUp` 带实例 id，
// 靠 `PreparationStatus.charChess[].soldPrice` 给卖出价。
//
// 对局记录只认「新的一次刷新」= 新的 `(round, refreshSeq)`。同一刷新的后续状态
// （买完少一格、冻结、升级……）不重复记，也不覆盖第一次记下的那一版。
// 这一组纯值 + `ShopTracker` 可以在单测里直接喂帧；全局队列是 `RecBook` 的输入。
// ---------------------------------------------------------------------------

/// 商店一个货位的原值（`AutoChessBattleStoreGoodInfo`）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShopGoodEvent {
    /// 货位（`slotId`，0 起）
    pub slot: i32,
    /// `chessIdentifier`：数字棋子 id（前端查 `autochess_chesses` 的 `identifier`）
    pub chess: i32,
    /// 标价
    pub price: i32,
    /// 是否冻结（该刷新快照时的原值）
    pub frozen: bool,
}

/// 商店的一版（`StoreInfo`；`round + refreshSeq`）。只在首次看到 `(round, seq)` 时进 `Records.shopRefreshes`。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShopRefreshEvent {
    pub round: i32,
    /// `StoreInfo.refreshSeq`
    pub seq: i32,
    pub level: i32,
    pub coin: i32,
    pub upgrade_price: i32,
    pub refresh_price: i32,
    /// 协议 `isSpecialGoods` 的枚举原值（`AutoChessBattleShopGoodsType`）
    pub goods_type: i32,
    pub free_refresh_cnt: i32,
    pub special_refresh: bool,
    pub goods: Vec<ShopGoodEvent>,
}

/// 一次**成功**的本机买入（`317 ShopBuyChessUp` + `354` 回包确认）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShopBuyEvent {
    pub round: i32,
    /// 下单时那一版商店的 `refreshSeq`
    pub seq: i32,
    pub slot: i32,
    pub is_special: bool,
    /// 被买走的那枚棋子（数字 `chessIdentifier`）
    pub chess: i32,
    /// 标价（下单那一版 `goods[].price`）
    pub price: i32,
}

/// 一次本机**卖出干员**（`325 DestroyChessUp` 且 `chessType == CHAR`）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShopSellEvent {
    pub round: i32,
    /// 卖出时那一版商店的 `refreshSeq`
    pub seq: i32,
    /// 卖掉的棋子实例（`chessInstId`）
    pub inst: i32,
    /// 这枚干员的数字 `chessIdentifier`
    pub chess: i32,
    /// 服务端 `charChess[].soldPrice`
    pub price: i32,
}

/// 一次抓包阶段攒出来的商店事件（`RecBook` 每拍取走）。
#[derive(Clone, Debug, Default)]
pub struct ShopEvents {
    pub refreshes: Vec<ShopRefreshEvent>,
    pub buys: Vec<ShopBuyEvent>,
    pub sells: Vec<ShopSellEvent>,
}

/// `AutoChessBattleStoreInfo.goods[]` 的线序：`slotId:u8 · price:u8 · chessIdentifier:i16 · isFrozen:u8`。
///
/// 注意 `StoreGoodInfo` 的声明顺序是 `chessIdentifier / slotId / price / isFrozen`，但手写的
/// `Read()` 实际按上面这条读（11-27 实机样本核过）。`StoreInfo` 的字段序：
/// `level:u8 · coin:u8 · upgradePrice:u8 · refreshPrice:u8 · isSpecialGoods:u8 ·
/// freeRefreshCnt:i8 · specialRefresh:u8 · goods:List · refreshSeq:u8`。
fn read_shop_good(r: &mut R) -> Result<ShopGoodEvent, String> {
    let slot = r.u8()? as i32;
    let price = r.u8()? as i32;
    let chess = r.u16()? as i16 as i32;
    let frozen = r.u8()? != 0;
    Ok(ShopGoodEvent { slot, chess, price, frozen })
}

/// `PreparationStatus` 的 `store` + `charChess`（只解到这两段，后面的尾巴不碰）。
///
/// 线序（反汇编 `AutoChessBattlePreparationStatus.Read` / `StoreInfo.Read` / `CharChess.Read`）：
///
/// ```text
/// u8 uidIndex · i16 hp · u8 round
/// store: level:u8 coin:u8 upgradePrice:u8 refreshPrice:u8 isSpecialGoods:u8
///        freeRefreshCnt:i8 specialRefresh:u8
///        u16 n + n × { slotId:u8 price:u8 chessIdentifier:i16 isFrozen:u8 }
///        refreshSeq:u8
/// u16 m + m × { instId:i32, equipInstIds: List<int>(u16 计数 + i32 元素),
///              chessIdentifier:i16, bondMaxAdd:i16, soldPrice:u8 }
/// ```
///
/// **store 前面没有可空标志 / 计数**。11-27 记的那段 306 样本
/// （`02 00 1b 03 | 01 00 03 01 00 00 00 00 01 … 03 01 01 7e 00 02 00 07`）按这条：
/// uid2 / hp27 / round3；lv1 / coin0 / up3 / ref1 / special0 / free0 / frozen0；
/// goods 计数 1 · `(slot 3, price 1, chess 382, frozen 0)` · refreshSeq 2；随后 charChess 计数 7 ——
/// 与当时那帧「charChess ×7」的字节对得上。之前的「store 起还差一格」是拿它当满店 5 格去反推了。
fn read_shop_state(r: &mut R) -> Result<ShopState, String> {
    let uid_index = r.u8()? as i32;
    let hp = r.u16()? as i16 as i32;
    let round = r.u8()? as i32;
    let level = r.u8()? as i32;
    let coin = r.u8()? as i32;
    let upgrade_price = r.u8()? as i32;
    let refresh_price = r.u8()? as i32;
    let goods_type = r.u8()? as i32;
    let free_refresh_cnt = r.u8()? as i8 as i32;
    let special_refresh = r.u8()? != 0;
    let goods_n = r.u16()? as usize;
    if goods_n > 16 {
        return Err(format!("goods 计数不合理：{goods_n}"));
    }
    let mut goods = Vec::with_capacity(goods_n);
    for _ in 0..goods_n {
        goods.push(read_shop_good(r)?);
    }
    let seq = r.u8()? as i32;
    let chars_n = r.u16()? as usize;
    if chars_n > 128 {
        return Err(format!("charChess 计数不合理：{chars_n}"));
    }
    let mut chars = Vec::with_capacity(chars_n);
    for _ in 0..chars_n {
        let inst = r.i32()?;
        let slots = r.u16()? as usize;
        if slots > 16 {
            return Err(format!("equipInstIds 计数不合理：{slots}"));
        }
        for _ in 0..slots {
            r.i32()?; // equipInstIds：自己卖出时用不到，但要吃对宽度才能接着读 soldPrice
        }
        let chess = r.u16()? as i16 as i32;
        let _bond_max_add = r.u16()? as i16;
        let sold_price = r.u8()? as i32;
        chars.push(ShopCharState { inst, chess, sold_price });
    }
    let state = ShopState {
        uid_index,
        hp,
        round,
        seq,
        level,
        coin,
        upgrade_price,
        refresh_price,
        goods_type,
        free_refresh_cnt,
        special_refresh,
        goods,
        chars,
    };
    validate_shop_state(&state)?;
    Ok(state)
}

/// 306/354 这份状态里的商店前缀。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct ShopState {
    uid_index: i32,
    hp: i32,
    round: i32,
    seq: i32,
    level: i32,
    coin: i32,
    upgrade_price: i32,
    refresh_price: i32,
    goods_type: i32,
    free_refresh_cnt: i32,
    special_refresh: bool,
    goods: Vec<ShopGoodEvent>,
    chars: Vec<ShopCharState>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShopCharState {
    pub inst: i32,
    pub chess: i32,
    pub sold_price: i32,
}

/// 值域自检：解码器碰到错位（字段序变了 / 截断后读到垃圾）时宁可拒收，不把垃圾写进存档。
fn validate_shop_state(s: &ShopState) -> Result<(), String> {
    if !(1..=4).contains(&s.uid_index) {
        return Err(format!("uidIndex 不在 1..=4：{}", s.uid_index));
    }
    if !(0..=99).contains(&s.hp) {
        return Err(format!("hp 不合理：{}", s.hp));
    }
    if !(1..=15).contains(&s.round) {
        return Err(format!("round 不在 1..=15：{}", s.round));
    }
    if !(0..=9).contains(&s.level) || !(0..=3).contains(&s.goods_type) {
        return Err(format!("商店等级 / 商品类型不合理：{} / {}", s.level, s.goods_type));
    }
    if s.goods.iter().any(|g| !(0..=15).contains(&g.slot) || g.price > 99 || g.chess < 0) {
        return Err("goods 字段越界".into());
    }
    if s.chars.iter().any(|c| c.chess < 0 || c.sold_price < 0) {
        return Err("charChess 字段越界".into());
    }
    Ok(())
}

/// `306 PreparationStatusDn` 的正文：从 `uidIndex` 直接开始。
fn decode_shop_status(body: &[u8]) -> Result<ShopState, String> {
    let mut r = R::new(body);
    read_shop_state(&mut r)
}

/// `354 AutoChessScenePreparationStatusResp`：
/// `请求序号:i32 · code:u8 · preparationStatus 计数:u16 · n 个 PreparationStatus`。
///
/// 10-23 的实机抓包（`.data/capture/match-0425-6101.pcap`）里 317 与 354 都**以同一个
/// `i32` 请求序号开头**（317: `00000006 02 00`，紧接着的 354: `00000006 00 0001 02…`）。
/// 反汇编的 `OnRead` 只读 `code` 之后的字段，这个序号是协议层统一写在前面的 ——
/// 按 `code` 在 offset 0 解会把序号首字节当 code、把序号后面的位置当计数错位。
/// 这个序号还能把「317 请求 → 354 回包」精确配上，不靠 FIFO 猜顺序。
///
/// `RetCode`：0 = SUC，1 = FAIL。`code` 后按 `u16 计数 + n 个 PreparationStatus` 解
///（n = 1 是常态；计数 0 = 这一包不带状态）。保留「code 后直接跟一个状态」的兜底。
fn decode_shop_response(body: &[u8]) -> Result<(i32, i32, Option<ShopState>), String> {
    let mut r = R::new(body);
    let req_seq = r.i32()?;
    let code = r.u8()? as i32;
    let rest = r.rest();
    if rest == 0 {
        return Ok((req_seq, code, None));
    }
    let at = r.p;
    // ① 线上形状：u16 计数 + n 个状态（n = 1 是常态）
    let mut r1 = R::new(&body[at..]);
    if let Ok(n) = r1.u16() {
        let n = n as usize;
        if n == 0 {
            return Ok((req_seq, code, None));
        }
        if (1..=4).contains(&n) {
            let mut last: Option<ShopState> = None;
            let mut ok = true;
            for _ in 0..n {
                match read_shop_state(&mut r1) {
                    Ok(st) => last = Some(st),
                    Err(_) => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                if let Some(st) = last {
                    return Ok((req_seq, code, Some(st)));
                }
            }
        }
    }
    // ② 兜底：直接跟一个 PreparationStatus
    let mut r2 = R::new(&body[at..]);
    match read_shop_state(&mut r2) {
        Ok(st) => Ok((req_seq, code, Some(st))),
        Err(e) => Err(format!("354 preparationStatus 解不开（code={code}）：{e}")),
    }
}

/// `317 ShopBuyChessUp`：`请求序号:i32 · slotId:u8 · isSpecial:u8`。
///
/// 10-23 实机 6 字节：`00000006 02 00` 是第 6 号请求、买 2 号槽（0 起）、不是特殊商品。
/// **前 4 字节的序号不能当 slotId**：之前只解前 2 个 u8 时，所有买入都读成
/// `(slot 0, isSpecial false)`，与「商店里确实移走的是别的槽位」对不上。
fn decode_shop_buy(body: &[u8]) -> Result<(i32, i32, bool), String> {
    let mut r = R::new(body);
    let req_seq = r.i32()?;
    let slot = r.u8()? as i32;
    let is_special = r.u8()? != 0;
    Ok((req_seq, slot, is_special))
}

/// `325 DestroyChessUp`：`chessInstId:i32 · chessType:u8`（`AutoChessItemType`）。
fn decode_shop_destroy(body: &[u8]) -> Result<(i32, i32), String> {
    let mut r = R::new(body);
    let inst = r.i32()?;
    let chess_type = r.u8()? as i32;
    Ok((inst, chess_type))
}

/// 302 扫描专用：把 `PreparationStatus` 在 `charChess` 之后还能核的几段列表也吃一遍，
/// 用来把「恰好长得像 store」的随机字节挡掉。字段宽度来自 306 已验证的结构。
fn read_shop_scan_tail(r: &mut R) -> Result<(), String> {
    // equipChess / trapChess：各 `u16 n + n × { instId:i32, chessIdentifier:u16 }`
    for _ in 0..2 {
        let n = r.u16()? as usize;
        if n > 64 {
            return Err(format!("equip/trap 计数不合理：{n}"));
        }
        for _ in 0..n {
            let inst = r.i32()?;
            let chess = r.u16()? as i32;
            if inst < 0 || chess < 0 || chess > 2047 {
                return Err("equip/trap 字段越界".into());
            }
        }
    }
    // positions：`u16 n + n × { instId, position, chessType, direction }`（4 × i32）
    let npos = r.u16()? as usize;
    if npos > 64 {
        return Err(format!("positions 计数不合理：{npos}"));
    }
    for _ in 0..npos {
        r.i32()?;
        r.i32()?;
        r.i32()?;
        r.i32()?;
    }
    // bonds：`u16 n + n × 7 字节`（bondIdentifier / 两个层数 / charCnt / isActive）
    let nb = r.u16()? as usize;
    if nb > 64 {
        return Err(format!("bonds 计数不合理：{nb}"));
    }
    for _ in 0..nb {
        let bid = r.u8()?;
        let _persist = r.u16()?;
        let _tmp = r.u16()?;
        let chars = r.u8()?;
        let _active = r.u8()?;
        if bid > 26 || chars > 20 {
            return Err("bond 字段越界".into());
        }
    }
    Ok(())
}

/// 在 `302 ChangeStatusDn` 的整帧里找**本机**的 `PreparationStatus` 商店前缀。
///
/// 为什么用扫描而不是顺序读：`302` 在 `specialPreparation` 之后还有 `preparationStatus`
/// （`List<AutoChessBattlePreparationStatus>`，每人一条），但按现在已钉的前段宽度走不到那。
/// `preparationStatus` 的每条头就是我们 306 已验证的同一结构（`uidIndex / hp / round /
/// store / charChess / …`）；用值域 + 尾段列表计数做自检，在 2–3 KB 的正文里逐字节试，
/// 只收 `uid == self` 且 `round == 302 头里的 round` 且**唯一**的候选。
///
/// 2026-12-20 用旧 10-23 抓包逐帧验过：每个可用的 302 对每个 uid 恰好命中 1 条；本机不在
/// 该帧时 0 条。它补的是「回合刚翻页、商店已换但还没人操作 → 没有 306」的初始整店快照。
fn scan_shop_state_in_302(body: &[u8], self_index: i32) -> Option<ShopState> {
    if self_index <= 0 || body.len() < 24 {
        return None;
    }
    let round = *body.get(2)? as i32;
    if !(1..=15).contains(&round) {
        return None;
    }
    let mut found: Option<ShopState> = None;
    for off in 3..body.len() {
        let mut r = R::new(body);
        r.p = off;
        let Ok(st) = read_shop_state(&mut r) else { continue };
        if st.uid_index != self_index || st.round != round {
            continue;
        }
        if read_shop_scan_tail(&mut r).is_err() {
            continue;
        }
        match &found {
            None => found = Some(st),
            Some(prev) if *prev == st => {}
            Some(_) => return None, // 出现两个不同候选 = 不可信，宁可不收
        }
    }
    found
}

/// 本机玩家序号：`300` 的 `selfIndex` 优先；对局中途启动时从落盘的 `scene.json` 补。
fn shop_self_index() -> Option<i32> {
    if let Some(s) = SCENE.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        if s.self_index > 0 {
            return Some(s.self_index);
        }
    }
    snapshot().map(|s| s.self_index).filter(|i| *i > 0)
}

/// 抓包线程里的商店跟踪器（不落盘，只把变化交给 `RecBook`）。
#[derive(Clone, Debug, Default)]
struct ShopTracker {
    /// 最新一份 `PreparationStatus` 的商店前缀（`306` 与成功的 `354` 都会更新）
    current: Option<ShopState>,
    /// 已经报给 `RecBook` 的最新刷新键 `(round, refreshSeq)`，同键不重复报
    last_refresh: Option<(i32, i32)>,
    /// 最近从 302 头 / 商店状态里看到的本局回合；`current.round` 比它旧 = 还没拿到新回合的商店
    last_seen_round: i32,
    /// 收到过 `315 ShopRefreshUp`、还没等到新商店状态：这期间 `current` 不可当作新一版来配槽位
    refresh_pending: bool,
    /// 已发出 317、还没等到 354 的买入请求（FIFO；一局里最多几条，保留上限防脏数据）
    pending_buys: VecDeque<PendingShopBuy>,
}

const SHOP_PENDING_BUYS_MAX: usize = 64;
const SHOP_EVENT_QUEUE_MAX: usize = 4096;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct PendingShopBuy {
    /// `317` 的 `i32` 请求序号；`354` 开头原样带回，按它对上（不靠 FIFO）
    req_seq: i32,
    slot: i32,
    is_special: bool,
    round: i32,
    seq: i32,
    chess: Option<i32>,
    price: Option<i32>,
}

impl ShopTracker {
    /// 新的一局从头开始（换局时由 `300` 触发）。
    fn reset(&mut self) {
        *self = ShopTracker::default();
    }

    /// 收到一份 306 / 354 里的商店状态。
    fn on_status(&mut self, st: ShopState, self_index: Option<i32>) -> ShopEvents {
        let mut out = ShopEvents::default();
        if let Some(si) = self_index {
            if si > 0 && st.uid_index != si {
                return out;
            }
        }
        if !(1..=15).contains(&st.round) {
            return out;
        }
        self.last_seen_round = st.round;
        self.refresh_pending = false;
        let key = (st.round, st.seq);
        if self.last_refresh != Some(key) {
            self.last_refresh = Some(key);
            out.refreshes.push(ShopRefreshEvent {
                round: st.round,
                seq: st.seq,
                level: st.level,
                coin: st.coin,
                upgrade_price: st.upgrade_price,
                refresh_price: st.refresh_price,
                goods_type: st.goods_type,
                free_refresh_cnt: st.free_refresh_cnt,
                special_refresh: st.special_refresh,
                goods: st.goods.clone(),
            });
        }
        self.current = Some(st);
        out
    }

    /// 收到上行 317：记下这次点击的槽位与当时能查到的棋子 / 价格，等 354 确认。
    fn on_buy(&mut self, req_seq: i32, slot: i32, is_special: bool) {
        let Some(cur) = self.current.as_ref() else { return };
        // 回合已翻页 / 刚发过刷新还没拿到新 store 时，`current` 是旧店：
        // 绝不拿它的同号槽位冒充这一次买的牌（等回包 / 下一条状态来）。
        let fresh = !self.refresh_pending
            && (self.last_seen_round <= 0 || cur.round == self.last_seen_round);
        let good = if fresh { cur.goods.iter().find(|g| g.slot == slot) } else { None };
        self.pending_buys.push_back(PendingShopBuy {
            req_seq,
            slot,
            is_special,
            round: cur.round,
            seq: cur.seq,
            chess: good.map(|g| g.chess),
            price: good.map(|g| g.price),
        });
        while self.pending_buys.len() > SHOP_PENDING_BUYS_MAX {
            self.pending_buys.pop_front();
        }
    }

    /// 302 头给了新回合，但商店状态还没解到：只把回合记下，让 317 不再信旧 `current`。
    fn note_round(&mut self, round: i32) {
        if (1..=15).contains(&round) && round != self.last_seen_round {
            self.last_seen_round = round;
        }
    }

    /// 收到 `315 ShopRefreshUp`（空体）：下一次状态到来前，旧 `current` 不能用来配买入槽位。
    fn note_refresh_request(&mut self) {
        self.refresh_pending = true;
    }

    /// 收到 354：按开头那个 `req_seq` 找到对应的 317；只有 `code == 0`（SUC）才记买入。
    fn on_buy_response(
        &mut self,
        req_seq: i32,
        code: i32,
        state: Option<ShopState>,
        self_index: Option<i32>,
    ) -> ShopEvents {
        let mut out = ShopEvents::default();
        let old = self.current.clone();
        // 实机 317↔354 的 req_seq 一一对应。只认对得上的那一条：
        // 没对上（回包丢了 / 中途重启）不凭 FIFO 乱配，免得把 A 的棋子记到 B 头上。
        let hit = self.pending_buys.iter().position(|p| p.req_seq == req_seq);
        if let Some(mut pb) = hit.and_then(|i| self.pending_buys.remove(i)) {
            if code == 0 {
                // 317 那一刻槽位查不到（快照还没跟上 / 特殊商品）：回包后看「同一 seq 下少掉的那一格」补。
                if pb.chess.is_none() || pb.price.is_none() {
                    if let (Some(old), Some(st)) = (old.as_ref(), state.as_ref()) {
                        if old.round == st.round && old.seq == st.seq {
                            let gone: Vec<&ShopGoodEvent> = old
                                .goods
                                .iter()
                                .filter(|g| !st.goods.iter().any(|n| n.slot == g.slot))
                                .collect();
                            if gone.len() == 1 {
                                pb.slot = gone[0].slot;
                                pb.chess = pb.chess.or(Some(gone[0].chess));
                                pb.price = pb.price.or(Some(gone[0].price));
                            }
                        }
                    }
                }
                // 仍查不到就**不记**：不拿槽位号 / 0 冒充棋子 id 与价格。
                if let (Some(chess), Some(price)) = (pb.chess, pb.price) {
                    out.buys.push(ShopBuyEvent {
                        round: pb.round,
                        seq: pb.seq,
                        slot: pb.slot,
                        is_special: pb.is_special,
                        chess,
                        price,
                    });
                }
            }
        }
        if let Some(st) = state {
            let more = self.on_status(st, self_index);
            out.refreshes.extend(more.refreshes);
        }
        out
    }

    /// 收到上行 325：只有 `chessType == CHAR(0)` 才是卖出干员；其他类型是销毁，不算卖。
    fn on_destroy(&mut self, inst: i32, chess_type: i32) -> ShopEvents {
        let mut out = ShopEvents::default();
        if chess_type != 0 {
            return out;
        }
        let Some(cur) = self.current.as_ref() else { return out };
        let Some(c) = cur.chars.iter().find(|c| c.inst == inst) else { return out };
        out.sells.push(ShopSellEvent {
            round: cur.round,
            seq: cur.seq,
            inst,
            chess: c.chess,
            price: c.sold_price,
        });
        out
    }
}

/// 内存兜底读到的一份 `PreparationStatus` 商店（`memrounds` 的轮询线程每拍构造）。
///
/// 用于补 `306` / `354` / `302` 还没到的空窗：开局首屏、回合刚翻页、刷新请求刚发还没回包。
/// 字段与 `read_shop_state` 解出来的同构；`chars` 是 `charChess` 的 `(inst, chessIdentifier,
/// soldPrice)`，让卖出价在只有内存状态时也对得上。
#[derive(Clone, Debug, Default)]
pub struct ShopMemoryState {
    pub uid_index: i32,
    pub round: i32,
    pub seq: i32,
    pub level: i32,
    pub coin: i32,
    pub upgrade_price: i32,
    pub refresh_price: i32,
    pub goods_type: i32,
    pub free_refresh_cnt: i32,
    pub special_refresh: bool,
    pub goods: Vec<ShopGoodEvent>,
    pub chars: Vec<ShopCharState>,
}

/// `memrounds` 的内存轮询把当前这一拍的商店交给抓包线程的跟踪器。
///
/// **只在当前没有同键状态时收**：内存副本偶尔比 `306` / `354` 慢一拍（买走少格后的旧
/// goods 还挂着），同 `(round, seq)` 的网络状态**不许被内存旧值盖回去**。
/// 新键则正常走 `on_status`（去重 / 发快照），因此补的是开屏与回合初那一版。
pub fn offer_shop_state_from_memory(m: ShopMemoryState) {
    let state = ShopState {
        uid_index: m.uid_index,
        hp: 0,
        round: m.round,
        seq: m.seq,
        level: m.level,
        coin: m.coin,
        upgrade_price: m.upgrade_price,
        refresh_price: m.refresh_price,
        goods_type: m.goods_type,
        free_refresh_cnt: m.free_refresh_cnt,
        special_refresh: m.special_refresh,
        goods: m.goods,
        chars: m.chars,
    };
    if validate_shop_state(&state).is_err() {
        return;
    }
    let (round, seq, n_goods) = (state.round, state.seq, state.goods.len());
    let out = {
        let mut g = SHOP_TRACKER.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(cur) = g.as_ref().and_then(|t| t.current.as_ref()) {
            if (state.round, state.seq) <= (cur.round, cur.seq) {
                // 同键：网络那份（可能已经买完少格）优先，内存不覆盖。
                // 更旧的键：内存副本偶尔比网络慢一拍，绝不能倒着再发一版快照。
                return;
            }
        }
        g.get_or_insert_with(ShopTracker::default)
            .on_status(state, Some(m.uid_index))
    };
    if !out.refreshes.is_empty() {
        crate::log_boot(&format!(
            "[shop] 内存兜底补到 R{round} seq{seq}（{n_goods} 格）"
        ));
    }
    emit_shop_events(out);
}

static SHOP_TRACKER: Mutex<Option<ShopTracker>> = Mutex::new(None);
static SHOP_REFRESH_EVENTS: Mutex<Vec<ShopRefreshEvent>> = Mutex::new(Vec::new());
static SHOP_BUY_EVENTS: Mutex<Vec<ShopBuyEvent>> = Mutex::new(Vec::new());
static SHOP_SELL_EVENTS: Mutex<Vec<ShopSellEvent>> = Mutex::new(Vec::new());
static SHOP_BAD_LOGGED: AtomicBool = AtomicBool::new(false);

fn shop_decode_failed(id: u32, error: &str) {
    if !SHOP_BAD_LOGGED.swap(true, Ordering::Relaxed) {
        crate::log_boot(&format!("[shop] {id} 商店流解码失败：{error}"));
    }
}

fn push_shop_capped<T>(q: &mut Vec<T>, item: T) {
    if q.len() >= SHOP_EVENT_QUEUE_MAX {
        let drop = q.len() - SHOP_EVENT_QUEUE_MAX + 1;
        q.drain(..drop);
    }
    q.push(item);
}

fn emit_shop_events(out: ShopEvents) {
    if !out.refreshes.is_empty() {
        let mut g = SHOP_REFRESH_EVENTS.lock().unwrap_or_else(|e| e.into_inner());
        for ev in out.refreshes {
            push_shop_capped(&mut g, ev);
        }
    }
    if !out.buys.is_empty() {
        let mut g = SHOP_BUY_EVENTS.lock().unwrap_or_else(|e| e.into_inner());
        for ev in out.buys {
            push_shop_capped(&mut g, ev);
        }
    }
    if !out.sells.is_empty() {
        let mut g = SHOP_SELL_EVENTS.lock().unwrap_or_else(|e| e.into_inner());
        for ev in out.sells {
            push_shop_capped(&mut g, ev);
        }
    }
}

/// `306 PreparationStatusDn`（下行）：一份完整的 `PreparationStatus`，只要前两段。
fn on_shop_status(body: &[u8]) {
    let st = match decode_shop_status(body) {
        Ok(st) => st,
        Err(e) => {
            shop_decode_failed(306, &e);
            return;
        }
    };
    let self_index = shop_self_index();
    let out = {
        let mut g = SHOP_TRACKER.lock().unwrap_or_else(|e| e.into_inner());
        g.get_or_insert_with(ShopTracker::default)
            .on_status(st, self_index)
    };
    emit_shop_events(out);
}

/// `302 ChangeStatusDn`（下行）：整份场景状态，`preparationStatus` 里也有本机的商店。
///
/// 回合刚翻页 / 没有任何操作时，可能只有这条能给出新回合的整版货物（没有 306 / 354）。
/// 只是**补充来源**：已有（round, refreshSeq）仍由 `on_status` 去重，不会多记。
fn on_302_shop(body: &[u8]) {
    // 即使这一帧没扫到商店状态，302 头里的 round 也要记下：
    // 回合一翻页，上一回合的 current 就不能再给 317 配槽位（否则会把上一版同号槽错配成购买）。
    let round = body.get(2).copied().unwrap_or(0) as i32;
    if (1..=15).contains(&round) {
        if let Some(t) = SHOP_TRACKER.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            t.note_round(round);
        }
    }
    let Some(self_index) = shop_self_index() else { return };
    let Some(st) = scan_shop_state_in_302(body, self_index) else { return };
    let out = {
        let mut g = SHOP_TRACKER.lock().unwrap_or_else(|e| e.into_inner());
        g.get_or_insert_with(ShopTracker::default)
            .on_status(st, Some(self_index))
    };
    emit_shop_events(out);
}

/// `315 ShopRefreshUp`（本机上行，空体）：只置一个「等新 store」的标记。
fn on_shop_refresh_up() {
    let mut g = SHOP_TRACKER.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(t) = g.as_mut() {
        t.note_refresh_request();
    }
}

/// `354 AutoChessScenePreparationStatusResp`（下行）：买棋的回包（成功 / 失败 + 新状态）。
fn on_shop_buy_response(body: &[u8]) {
    let (req_seq, code, state) = match decode_shop_response(body) {
        Ok(v) => v,
        Err(e) => {
            shop_decode_failed(354, &e);
            return;
        }
    };
    let self_index = shop_self_index();
    let out = {
        let mut g = SHOP_TRACKER.lock().unwrap_or_else(|e| e.into_inner());
        g.get_or_insert_with(ShopTracker::default)
            .on_buy_response(req_seq, code, state, self_index)
    };
    emit_shop_events(out);
}

/// `317 ShopBuyChessUp`（本机上行）：请求序号 + 槽位 + 是否特殊商品。
fn on_shop_buy(body: &[u8]) {
    let Ok((req_seq, slot, is_special)) = decode_shop_buy(body) else {
        shop_decode_failed(317, "317 正文长度不足");
        return;
    };
    let mut g = SHOP_TRACKER.lock().unwrap_or_else(|e| e.into_inner());
    g.get_or_insert_with(ShopTracker::default)
        .on_buy(req_seq, slot, is_special);
}

/// `325 DestroyChessUp`（本机上行）：实例 + 棋子类型；`CHAR` 才是卖干员。
fn on_shop_destroy(body: &[u8]) {
    let Ok((inst, chess_type)) = decode_shop_destroy(body) else {
        shop_decode_failed(325, "325 正文长度不足");
        return;
    };
    let out = {
        let mut g = SHOP_TRACKER.lock().unwrap_or_else(|e| e.into_inner());
        match g.as_mut() {
            Some(t) => t.on_destroy(inst, chess_type),
            None => ShopEvents::default(),
        }
    };
    emit_shop_events(out);
}

/// `RecBook` 每拍取走这一拍之前的商店事件（对局记录 `Records.shop*` 的唯一出口）。
pub fn take_shop_events() -> ShopEvents {
    let refreshes = std::mem::take(
        &mut *SHOP_REFRESH_EVENTS.lock().unwrap_or_else(|e| e.into_inner()),
    );
    let buys =
        std::mem::take(&mut *SHOP_BUY_EVENTS.lock().unwrap_or_else(|e| e.into_inner()));
    let sells = std::mem::take(
        &mut *SHOP_SELL_EVENTS.lock().unwrap_or_else(|e| e.into_inner()),
    );
    ShopEvents { refreshes, buys, sells }
}

/// 换局 / 回合倒退清掉上一局还没取完的事件。
pub fn clear_shop_events() {
    SHOP_REFRESH_EVENTS.lock().unwrap_or_else(|e| e.into_inner()).clear();
    SHOP_BUY_EVENTS.lock().unwrap_or_else(|e| e.into_inner()).clear();
    SHOP_SELL_EVENTS.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

/// 换局（新的 `300`）重置当前快照 / 已报刷新键 / 未配对买入。
fn reset_shop_tracker() {
    if let Some(t) = SHOP_TRACKER.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        t.reset();
    }
}

/// `802` 本局全量同步（选策略屏就发，比 `300` 早几分钟；在**匹配服**上）
const ID_MATCH_SYNC: u32 = 802;

/// `SIO_RCVALL`（`_WSAIOW(IOC_VENDOR, 1)`）。windows-sys 没导出，自己写。
#[cfg(target_os = "windows")]
const SIO_RCVALL: u32 = 0x9800_0001;
/// `RCVALL_ON`
#[cfg(target_os = "windows")]
const RCVALL_ON: u32 = 1;
/// `SOL_SOCKET` / `SO_RCVTIMEO`（`windows-sys` 的 WinSock 模块里有，这里照写一份省得依赖特性开关）
#[cfg(target_os = "windows")]
const SOL_SOCKET_I: i32 = 0xFFFF;
#[cfg(target_os = "windows")]
const SO_RCVTIMEO_I: i32 = 0x1006;
/// `SO_RCVBUF`（内核给这个 socket 的接收缓冲）—— 抓包丢帧的主要来源就是它。
#[cfg(target_os = "windows")]
const SO_RCVBUF_I: i32 = 0x1002;

// ---------------------------------------------------------------------------
// 对外形状（前端 `layers/net.ts` 一一对应）
// ---------------------------------------------------------------------------

/// 一位玩家（`AutoChessBattlePlayerStaticInfo` 里 HUD 用得到的那几项）。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetPlayer {
    /// 玩家序号（1~4，服务端给的 `index`）
    pub index: i32,
    /// 服务端 uid（字符串，可能带前导 0）
    pub uid: String,
    /// 策略（`band_substitute` 这种；查 `autochess_bands.json`）
    pub band_id: String,
    /// 昵称（名片上的名字，空串 = 没读到）
    pub nick: String,
    /// 这一位的禁用干员分组（10 条，与 `bannedBonds` 同名）
    pub banned_units: Vec<NetBannedUnit>,
    /// 这一位的**自选（DIY）棋子 → 真实干员**（ADR-0115）。
    ///
    /// 自选棋子在静态数据里是空壳（`chess_char_5_diy2_a` 的 `charId` / `charName` 都是空的），
    /// 谁把哪个干员塞进了哪一号自选位**只有服务端这份 squad 知道**，而且**每人一份**：
    /// 同一局里 A 的自选 2 号可能是 `char_1035_wisdel`，B 的自选 2 号可能是别人。
    ///
    /// `#[serde(default)]`：采集端要写这一格；老版本采集端写的
    /// `scene.json` 没有它 —— 没有这一行整份 `NetScene` 解不出来，自动编排会一个 `300` 都看不到。
    #[serde(default)]
    pub diy: Vec<NetSquadUnit>,
}

/// 「棋子 → 真实干员」一条（抓包 `300` 每人 squad 里的一项，ADR-0115）。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetSquadUnit {
    /// 棋子 id（`chess_char_5_diy2_a`；自选位就是这一族）
    pub chess_id: String,
    /// 真实干员 id（`char_1035_wisdel`；查 `/avatar/<charId>.png` 与名字用）
    pub char_id: String,
}

/// 一条「某盟约下被禁用的干员」（`BannedUnit`）。
///
/// **这是 HUD 之前没有的数据**：用户 2026-09-28 的需求里写的是「禁用干员（可从被禁用的盟约
/// 中推断）」，现在不用推断了 —— 服务端每人一份直接给。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetBannedUnit {
    /// 盟约 id（`yanShip` 等，与 `autochess_bonds.json` 的 `bondId` 同源）
    pub bond_id: String,
    /// 这条盟约下被禁用的棋子 `identifier`（查 `autochess_chesses.json` 换成干员）
    pub chess_identifiers: Vec<u16>,
}

/// 一张「机变 / 悬赏决策」候选（`AutoChessBattleSpPrepareSlot`）。
///
/// `unit_id` 就是载荷键（`enemyeffect_15_6` 这种），拿去查 `autochess_bounties.json`
/// 就是卡面标题 / 描述 / 敌人 / 金币 —— **不需要 OCR**（ADR-0061）。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetBountySlot {
    /// 载荷键（`autochess_bounties.json` 的 `key`）
    pub unit_id: String,
    /// 屏上第几格（0 起）
    pub slot_id: i32,
    /// 价格（本季实测全是 0）
    pub price: i32,
}

/// 「谁选了第几张」（`AutoChessBattleSpPreparePlayer`）。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetBountyPick {
    /// 玩家序号（1~4）
    pub uid_index: i32,
    /// 选了第几格；`-1` = 还没选
    pub choice: i32,
}

/// **机变 / 悬赏决策的候选**（`302 ChangeStatusDn` 的 `specialPreparation`，ADR-0061）。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetBounty {
    /// 这一屏出现在第几回合（R3 / R9 / R11）
    pub round: i32,
    pub slots: Vec<NetBountySlot>,
    pub picks: Vec<NetBountyPick>,
    /// `enemy_initial_4` / `bossInitial_2` / `hardbuff_select_3`
    pub sp_id: String,
    /// 选择截止（unix 秒）
    pub fin_ts: i64,
    /// 这一局种子（与 `NetScene.stage_seed` 对账，避免把上一局的候选留在界面上）
    pub seed: i32,
    /// 收到这一刻（unix 秒）
    pub got_at: u64,
    pub src: String,
}

/// **本局开局常量**（`300` 解出来的全部）。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetScene {
    /// `mode_multi_abyss`（终极模拟）
    pub mode_id: String,
    /// 战场关卡 id：`act3autochess_m03`（= 战场 #03）
    pub stage_id: String,
    /// 本局首领（`boss_7`）
    pub boss_id: String,
    /// 隐秘核心（`boss_14`）
    pub hidden_boss_id: String,
    /// 这一局的种子（复现同一局的钥匙）
    pub stage_seed: i32,
    /// 「自己」是 4 人里的哪一个（1~4）
    pub self_index: i32,
    /// 本局**禁用**的盟约（10 条）
    pub banned_bonds: Vec<String>,
    /// 本局抽中的 3 类特训（`ELEMENT` / `TIMES` / `REBORN`）
    pub enemy_types: Vec<String>,
    /// 4 名玩家
    pub players: Vec<NetPlayer>,
    /// 服务端给的 `sceneDetail` 头（`state` / `round` 进局时就对得上 `302`）
    pub state: i32,
    pub round: i32,
    /// 收到这一刻（unix 秒）
    pub got_at: u64,
    /// 来源标记（`net`）—— 前端据此区分这份数据是抓包来的还是内存读的
    pub src: String,
}

// ---------------------------------------------------------------------------
// 全局状态
// ---------------------------------------------------------------------------

static RUNNING: AtomicBool = AtomicBool::new(false);
/// 还活着的抓包线程数（每张网卡一个）。最后一个退出时才把 `RUNNING` 归零。
static LIVE: AtomicUsize = AtomicUsize::new(0);
/// 收到的 IP 包总数（**不管认不认得出协议**）。
///
/// 这一格是为了把「一个问题」拆成两个：`pkts = 0` 是**根本没收到包**（绑错网卡 / 没提权 /
/// 防火墙），`pkts > 0 而 frames = 0` 是**收到了但断不出帧**（形状判定 / seq 重组）。
/// 2026-11-27 白等三局就是因为没有这一格，只能靠猜。
static PKTS: AtomicU64 = AtomicU64::new(0);
/// 6101 的上行 / 下行包数。下行恒为 0 就说明抓包方式只看到「发出」方向。
static UP: AtomicU64 = AtomicU64::new(0);
static DOWN: AtomicU64 = AtomicU64::new(0);
/// 解析出的**入站 / 出站 TCP 包**总数（不分端口）。
///
/// 为什么单独记：防火墙没给本 exe 放行时，入站 TCP 一个都到不了 raw socket，而 `pkts` 照样有值
/// （出站 + ICMP 走系统内置规则）。所以 `tcp_in > 0` 是「规则到底生效没有」最直接的证据
/// （ADR-0171 §2 的 A/B 就是拿这一格对出来的）。
static TCP_IN: AtomicU64 = AtomicU64::new(0);
static TCP_OUT: AtomicU64 = AtomicU64::new(0);
/// 最近一份 `300`（`None` = 还没抓到过）
static SCENE: Mutex<Option<NetScene>> = Mutex::new(None);
/// 诊断：抓到过几条 `300`、连过几条 6101 流
static STATS: Mutex<NetStats> = Mutex::new(NetStats {
    frames: 0,
    syncs: 0,
    streams: 0,
    pkts: 0,
    ours: 0,
    ids: std::collections::BTreeMap::new(),
    up: 0,
    down: 0,
    tcp_in: 0,
    tcp_out: 0,
    last_game_at: 0,
    last_error: String::new(),
    last_stream: String::new(),
    bound: String::new(),
    bounty_syncs: 0,
});

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetStats {
    /// 断出来多少帧（全 ID）
    pub frames: u64,
    /// 解出多少条 `300`
    pub syncs: u64,
    /// 见过多少条 TCP 流（含被判「不是我们的」那些）
    pub streams: u64,
    /// 收到的 IP 包总数（不管认不认得出协议）。`0` = 根本没收到包，`>0` 而 `frames=0` = 收到了但断不开
    pub pkts: u64,
    /// 被判定为「我们的协议」的流数。
    ///
    /// 与 `frames` 合起来才能分流：`ours=0` 是**一条都没认出来**（形状判定 / 端口问题）；
    /// `ours>0` 而 `frames=0` 是**认出来了但断不出帧**（seq 重组 / 帧头不对）。
    pub ours: u64,
    /// 每个消息号断出多少帧（诊断用：能一眼看出「`300` 到底在不在里面」）
    pub ids: std::collections::BTreeMap<u32, u64>,
    /// 6101 的**上行**包数（本机发出）
    pub up: u64,
    /// 6101 的**下行**包数（服务端发来）。`0` = 根本没收到下行，那是抓包方式的问题，不是解码
    pub down: u64,
    /// 解析出的**入站 TCP 包**总数（不分端口）。
    ///
    /// 防火墙没放行时这一格恒为 0，而入站 ICMP 照样能进 —— 见 ADR-0171 §2。
    #[serde(default)]
    pub tcp_in: u64,
    /// 解析出的**出站 TCP 包**总数
    #[serde(default)]
    pub tcp_out: u64,
    /// 最近一次在对局端口上看到包的时刻（unix 秒；0 = 本轮还没见过）。
    ///
    /// 结束判定（`maybe_mark_ended`）用的就是它 —— 隔了多久没包，是「这局还活着吗」的唯一信号。
    #[serde(default)]
    pub last_game_at: u64,
    /// 最近一次失败原因（空串 = 没失败）
    pub last_error: String,
    /// 最近一次断出帧的那条流（`"106.14.87.204:6101>192.168.1.60:3221"`）。
    ///
    /// 为什么要记：服务器 IP 每次都可能不同（`106.14.87.204` / `139.224.113.72`），
    /// 出问题时第一件事就是看「到底哪条流被认成了我们的」。
    pub last_stream: String,
    /// 这次绑了哪几张网卡（逗号分隔）。本机多网卡，绑错一张就整局收不到 —— 必须能看见。
    pub bound: String,
    /// 解出多少条「机变 / 悬赏决策」候选（`302.specialPreparation`，ADR-0061）。
    /// `0` 而 `300` 有值 = 这局还没到悬赏档（R3 之前），不是解码坏了。
    #[serde(default)]
    pub bounty_syncs: u64,
}

/// 采集源：`true` = 进程内 Rust raw socket（ADR-0171），`false` = 还没起（`stats()` 退回读盘上那份）。
///
/// 为什么要这个开关：两条路的产物同名（`scene.json` / `stats.json`），同时写会互相覆盖，
/// 所以只能有一侧在跑；退回旧路时设 `NETSNIFF_SRC=py`。
static RUST_MODE: AtomicBool = AtomicBool::new(false);
/// 最近一次在**对局端口**上看到包的时刻（毫秒）。
///
/// 服务端在对局结束时**不发任何消息**，所以「结束」只能从「多久没包」推（ADR-0171 §4.1）。
static LAST_GAME_MS: AtomicU64 = AtomicU64::new(0);
/// 采集代数：每次 `start_rust` 递增。
///
/// 看守 / 统计线程带着自己的代号跑，**换代就退** —— 否则 `stop()` → `start()` 一次就多一份
/// 常驻线程（它们等 5 s / 30 s 才醒，醒来时 `RUNNING` 又已经是 true 了）。
static WATCH_GEN: AtomicU64 = AtomicU64::new(0);
/// 本局匹配服取证文件的时刻（`match-6001-<ts>.jsonl`；0 = 这轮没开）
static MATCH_FILE_TS: AtomicU64 = AtomicU64::new(0);
/// 已经写了多少行（一局上限 1200，防爆）
static MATCH_LINES: AtomicU64 = AtomicU64::new(0);

/// 最近一份 `300`：**读采集端写的 `scene.json`**。
pub fn snapshot() -> Option<NetScene> {
    let p = out_dir()?.join("scene.json");
    let text = std::fs::read_to_string(p).ok()?;
    serde_json::from_str(&text).ok()
}

/// `scene.json` 的写入时刻（unix 秒）——**本局开赛时刻**（ADR-0072 的换局水位线）。
///
/// 采集端的规矩是「进局那一刻写、对局结束删」，所以它的 mtime 就是这一局的起点，
/// 不用再从包里解时间戳。文件不在 = 现在没有对局（返回 `None`）。
pub fn scene_at() -> Option<u64> {
    let p = out_dir()?.join("scene.json");
    let t = std::fs::metadata(p).ok()?.modified().ok()?;
    t.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_secs())
}

/// 诊断计数：**读采集端写的 `stats.json`**（它每 10 秒刷一次），再叠上 Rust 自己知道的错误。
pub fn stats() -> NetStats {
    // Rust 采集时计数就在本进程里，不用再去读采集端写的文件（那份是旧路径的产物）
    if RUST_MODE.load(Ordering::SeqCst) {
        return live_stats();
    }
    let mut s = out_dir()
        .and_then(|d| std::fs::read_to_string(d.join("stats.json")).ok())
        .and_then(|t| serde_json::from_str::<NetStats>(&t).ok())
        .unwrap_or_default();
    // 只有 Rust 自己知道的错误（防火墙规则 / raw socket 起不来）不在盘上那份里，叠回来
    let e = STATS.lock().unwrap().last_error.clone();
    if !e.is_empty() {
        s.last_error = e;
    }
    s
}

/// 本进程内计数拼成的 `NetStats`（Rust 采集那条路用）。
///
/// `STATS` 里已经攒了帧 / 流 / 认出 / 消息号分布；`pkts` / `up` / `down` 是三个独立原子量
/// （热路径上不想每一拍都去抢锁），这里合起来。
fn live_stats() -> NetStats {
    let mut s = STATS.lock().unwrap().clone();
    s.pkts = PKTS.load(Ordering::Relaxed);
    s.up = UP.load(Ordering::Relaxed);
    s.down = DOWN.load(Ordering::Relaxed);
    s.tcp_in = TCP_IN.load(Ordering::Relaxed);
    s.tcp_out = TCP_OUT.load(Ordering::Relaxed);
    s.last_game_at = LAST_GAME_MS.load(Ordering::Relaxed) / 1000;
    s
}

/// 抓包统计里的「消息号 → 帧数」，**键当字符串读**（`NetStats.ids` 是 `BTreeMap<u32,_>`，
/// 但 `stats.json` 里的键是字符串，直接整份解会连带把 `ids` 丢掉 —— 2026-11-30 08:xx 实机
/// 就是这么「解析成功、但 `ids` 空了 0 项」）。这里只从 `serde_json::Value` 里挑这一格。
pub fn ids_raw() -> std::collections::BTreeMap<String, u64> {
    let Some(dir) = out_dir() else { return Default::default() };
    let Ok(text) = std::fs::read_to_string(dir.join("stats.json")) else { return Default::default() };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { return Default::default() };
    let Some(map) = v.get("ids").and_then(|x| x.as_object()) else { return Default::default() };
    map.iter().filter_map(|(k, n)| n.as_u64().map(|n| (k.clone(), n))).collect()
}

/// 一条漏怪 / 联防击杀上行事件（采集端 `leaks.jsonl`：`337` 自己作战 / `369` 联防漏怪 / `367` 联防击杀）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NetLeak {
    /// 采集端写的毫秒时间（用它判「这一局开始之后才收到的」）
    pub ms: u64,
    /// 协议号（`337` / `369` / `367`）
    pub id: i32,
    /// 正文 hex（`337` 是 5 字节：`enemyInstId` + 是否召唤物）
    pub hex: String,
}

/// 读采集端的 `leaks.jsonl`（整份；一局几十行，读文件 + 解析很便宜）。
///
/// 为什么不走 `stats.json`：它 **10 s 才刷一次**，而漏怪帧是一批一批连发的 —— 10 s 的滞后
/// 会把「哪一回合漏的」记错（回合切换就是十几秒的事）。`leaks.jsonl` 是每条立刻写盘的。
pub fn leaks_raw() -> Vec<NetLeak> {
    let Some(dir) = out_dir() else { return Vec::new() };
    let Ok(text) = std::fs::read_to_string(dir.join("leaks.jsonl")) else { return Vec::new() };
    text.lines()
        .filter_map(|line| {
            let v: serde_json::Value = serde_json::from_str(line).ok()?;
            Some(NetLeak {
                ms: v.get("ms")?.as_u64()?,
                id: v.get("id")?.as_i64()? as i32,
                hex: v.get("hex")?.as_str()?.to_string(),
            })
        })
        .collect()
}

/// 抓包在跑吗（= 抓包线程还活着；实测线程全退时 `RUNNING` 会归零）。
pub fn running() -> bool {
    RUNNING.load(Ordering::SeqCst)
}

/// 输出目录：`%APPDATA%\com.arknights.strongholdhud\netsniff\`
fn out_dir() -> Option<std::path::PathBuf> {
    let appdata = std::env::var("APPDATA").ok()?;
    Some(
        std::path::Path::new(&appdata)
            .join("com.arknights.strongholdhud")
            .join("netsniff"),
    )
}

/// 开一次。**幂等**：已经在跑就直接返回（`start_rust` 自己判）。
///
/// 采集在**本进程内**做：raw socket + `SIO_RCVALL`，开抓前先给本 exe 加防火墙入站放行规则
/// （ADR-0171）。2026-12-11 之前这里是拉起一个 Python 子进程，那条路已经下线。
pub fn start() {
    start_rust();
}

/// 防火墙入站放行规则的名字（ASCII，避免 `netsh` 参数走系统代码页时出岔子）。
#[cfg(target_os = "windows")]
const FW_RULE: &str = "StrongholdHUD-NetTap";

/// 保证本 exe 有一条防火墙**入站放行**规则。
///
/// **为什么是必需件**（ADR-0171 §2）：`SIO_RCVALL` 拿到的入站副本要过防火墙的按程序放行，
/// 没有规则时入站 TCP 全丢、只剩出站 —— 表现是「抓包明明在跑，`300` 一个收不到」。
/// 旧路径（Python 采集端）之所以能收，只是因为 `python.exe` 身上有历史遗留的放行规则。
///
/// 做法是**先删再加**：规则要指向当前这个 exe（debug / 安装版路径不同），比对 `netsh` 的中文
/// 输出不可靠，删了重建最省事；用不到 0.3 s，而且只在 `start()` 第一次被调时跑一遍。
///
/// 失败不拦启动：规则可能本来就在（删/加都报错也一样能收），把原因写进 `last_error` 让自检说清。
#[cfg(target_os = "windows")]
fn ensure_firewall_rule() -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    let exe = std::env::current_exe().map_err(|e| format!("取 exe 路径失败：{e}"))?;
    let exe = exe.to_string_lossy().into_owned();
    let name = format!("name={FW_RULE}");
    // 用全路径：管理员进程的 PATH 可能被精简过，靠 `netsh` 裸名找不到就白搭
    let netsh = std::env::var("SystemRoot")
        .map(|r| format!("{r}\\System32\\netsh.exe"))
        .unwrap_or_else(|_| "netsh".to_string());
    let cmd = |args: &[&str]| {
        std::process::Command::new(&netsh)
            .args(args)
            .creation_flags(NO_WINDOW)
            .output()
    };
    let _ = cmd(&["advfirewall", "firewall", "delete", "rule", &name]);
    let out = cmd(&[
        "advfirewall",
        "firewall",
        "add",
        "rule",
        &name,
        "dir=in",
        "action=allow",
        // ⚠️ **不要给路径加引号**：这里是 `Command::args` 直接把参数交给 netsh（不经过 cmd），
        // 一个 argv 里带空格本来就没问题；反过来，带上字面引号会被 netsh 当成路径的一部分，
        // 报「The application contains invalid characters, or is an invalid length」。
        // 2026-12-13 装到 `C:\Program Files\…` 才暴露：开发版路径不带空格，本地一直没看出来。
        &format!("program={exe}"),
        "enable=yes",
        "profile=any",
    ])
    .map_err(|e| format!("跑 netsh 失败：{e}"))?;
    if out.status.success() {
        crate::log_boot(&format!("防火墙：入站放行规则已指向 {exe}"));
        return Ok(());
    }
    let code = out.status.code().unwrap_or(-1);
    let mut msg = decode_oem(&out.stdout);
    let err = decode_oem(&out.stderr);
    if !err.is_empty() {
        if !msg.is_empty() {
            msg.push(' ');
        }
        msg.push_str(&err);
    }
    let e = format!("netsh 退出码 {code}：{msg}");
    crate::log_boot(&format!("防火墙：入站放行规则没放上（{e}）"));
    Err(e)
}

/// 把子进程输出里的 **OEM 代码页**字节（中文系统 = 936）解成 String。
///
/// netsh 是控制台程序，中文环境的报错按 OEM 码页输出；直接 `from_utf8_lossy` 会变成一串 `���`，
/// 用户报「防火墙没放上」时自检里看到的就是乱码，等于没信息。
#[cfg(target_os = "windows")]
fn decode_oem(bytes: &[u8]) -> String {
    use windows_sys::Win32::Globalization::{MultiByteToWideChar, CP_OEMCP};
    if bytes.is_empty() {
        return String::new();
    }
    let len = bytes.len() as i32;
    let n = unsafe { MultiByteToWideChar(CP_OEMCP, 0, bytes.as_ptr(), len, std::ptr::null_mut(), 0) };
    if n <= 0 {
        return String::from_utf8_lossy(bytes).trim().to_string();
    }
    let mut buf = vec![0u16; n as usize];
    let m = unsafe { MultiByteToWideChar(CP_OEMCP, 0, bytes.as_ptr(), len, buf.as_mut_ptr(), n) };
    if m <= 0 {
        return String::from_utf8_lossy(bytes).trim().to_string();
    }
    String::from_utf16_lossy(&buf[..m as usize]).trim().to_string()
}

#[cfg(not(target_os = "windows"))]
fn ensure_firewall_rule() -> Result<(), String> {
    Ok(())
}

/// 开一次（进程内 Rust raw socket，ADR-0171）：每张本机 IPv4 一条线程。
///
/// 为什么每张网卡都要单独一条：`SIO_RCVALL` 必须绑**具体接口地址**（`0.0.0.0` 直接被拒），
/// 而本机有以太网 / WLAN / Radmin 三张，绑错一张就整局收不到 —— 见 ADR-0059 §5.2。
#[cfg(target_os = "windows")]
fn start_rust() {
    if RUNNING.load(Ordering::SeqCst) {
        return;
    }
    // 先把采集源钉成 Rust：哪怕下面枚举网卡失败，自检也该显示「抓包没起来」（ADR-0171）
    RUST_MODE.store(true, Ordering::SeqCst);
    let ips = local_ipv4s();
    if ips.is_empty() {
        STATS.lock().unwrap().last_error = "枚举不到本机 IPv4（不知道该绑哪张网卡）".into();
        RUST_MODE.store(false, Ordering::SeqCst);
        return;
    }
    RUNNING.store(true, Ordering::SeqCst);
    *SCENE.lock().unwrap() = None;
    LAST_GAME_MS.store(0, Ordering::Relaxed);
    LIVE.store(ips.len(), Ordering::SeqCst);
    // 新一轮采集从零计数（`stop()` 之后重启不该把上一轮的数字带上）
    PKTS.store(0, Ordering::SeqCst);
    UP.store(0, Ordering::SeqCst);
    DOWN.store(0, Ordering::SeqCst);
    TCP_IN.store(0, Ordering::SeqCst);
    TCP_OUT.store(0, Ordering::SeqCst);
    *STATS.lock().unwrap() = NetStats::default();
    let gen = WATCH_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    // 匹配服的逐帧取证：一局一个文件（与旧采集端同名同形，方便拿历史日志对照）
    MATCH_FILE_TS.store(now_secs(), Ordering::Relaxed);
    MATCH_LINES.store(0, Ordering::Relaxed);
    // 规则先落地再开抓：没有它入站 TCP 会被静默拦掉（ADR-0171 §4.2）
    let fw_err = ensure_firewall_rule().err();
    {
        let mut s = STATS.lock().unwrap();
        s.bound = ips
            .iter()
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join(",");
        s.last_error.clear();
    }
    if let Some(e) = fw_err {
        // 不拦启动：规则可能本来就在；把原因留给自检说清（入站包大概率会被拦）
        STATS.lock().unwrap().last_error = format!("防火墙入站规则没放上：{e}");
    }
    spawn_watchdog(gen);
    for ip in ips {
        std::thread::spawn(move || {
            // 线程 panic 也要收尾：否则 `LIVE` 永远不归零、`RUNNING` 一直写着「运行中」，
            // 之后每次 `start()` 都会在幂等检查那里直接返回 —— 表现就是「抓包再也不工作了」
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| thread_main(ip)));
            match r {
                Ok(Ok(())) => {}
                Ok(Err(e)) => STATS.lock().unwrap().last_error = e,
                Err(_) => {
                    STATS.lock().unwrap().last_error = format!("抓包线程 {ip} panic 了");
                }
            }
            // 最后一条线程退出时才把 `RUNNING` 归零
            if LIVE.fetch_sub(1, Ordering::SeqCst) == 1 {
                RUNNING.store(false, Ordering::SeqCst);
            }
        });
    }
}

#[cfg(not(target_os = "windows"))]
fn start_rust() {
    STATS.lock().unwrap().last_error = "这个平台没有 raw socket".into();
}

/// 停：杀掉采集子进程 / 让 raw socket 线程退出。
pub fn stop() {
    // 先把当前计数落一份：`RUST_MODE` 一清，`stats()` 就改去读文件了
    if RUST_MODE.load(Ordering::SeqCst) {
        write_stats_file();
    }
    RUNNING.store(false, Ordering::SeqCst);
    RUST_MODE.store(false, Ordering::SeqCst);
    MATCH_FILE_TS.store(0, Ordering::SeqCst);
}

// ---------------------------------------------------------------------------
// raw socket
// ---------------------------------------------------------------------------

/// 本机所有可用的 IPv4（每张网卡一个）。
///
/// 为什么要枚举而不是「猜出口 IP」：这台机器有四张网卡（以太网 `192.168.1.60`、WLAN
/// `192.168.1.13`、Radmin `26.190.146.216`、链路本地），**以太网和 WLAN 的默认路由 metric
/// 都是 0** —— `connect(8.8.8.8)` 让内核挑出口，挑到 WLAN 就**整局一帧都收不到**：线程写着
/// 「运行中」，`netsniff/` 目录一条没有（2026-11-27 实机白等一局 40 分钟）。
///
/// 试过绑 `0.0.0.0`：`SIO_RCVALL` 拒了（文档说必须绑具体接口，实测确实如此）。
/// 所以只能**每张网卡各开一个 socket**。
///
/// 过滤掉：回环、链路本地（169.254）、以及 0。Radmin 那种虚拟网卡留着无害
/// （收不到就收不到，反正线程只认帧形状）。
#[cfg(target_os = "windows")]
fn local_ipv4s() -> Vec<Ipv4Addr> {
    // 调试用：设 `NETSNIFF_ONLY_IP=1` 时只绑以太网那张，用来验证「多 socket 同时 RCVALL
    // 会不会互相干扰」（实测：三 socket 时下行恒 0，单 socket 时上下行都有）
    if std::env::var("NETSNIFF_ONLY_IP").is_ok() {
        return vec![Ipv4Addr::new(192, 168, 1, 60)];
    }
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetAdaptersAddresses, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
        GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows_sys::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};

    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size: u32 = 16 * 1024;
    let mut buf: Vec<u8> = vec![0; size as usize];
    let rc = unsafe {
        GetAdaptersAddresses(
            AF_INET as u32,
            flags,
            std::ptr::null_mut(),
            buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH,
            &mut size,
        )
    };
    if rc != 0 {
        // 缓冲不够时 API 会把 size 改大：一次不够就再试一次
        buf = vec![0; size as usize];
        let rc2 = unsafe {
            GetAdaptersAddresses(
                AF_INET as u32,
                flags,
                std::ptr::null_mut(),
                buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH,
                &mut size,
            )
        };
        if rc2 != 0 {
            return Vec::new();
        }
    }

    let mut out = Vec::new();
    unsafe {
        let mut cur = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while !cur.is_null() {
            let mut ua = (*cur).FirstUnicastAddress;
            while !ua.is_null() {
                let sa = (*ua).Address.lpSockaddr;
                if !sa.is_null() && (*sa).sa_family == AF_INET {
                    let a = &*(sa as *const SOCKADDR_IN);
                    // `S_addr` 是网络序塞进 u32：`to_ne_bytes` 拿到的就是内存里的四个字节
                    let b = a.sin_addr.S_un.S_addr.to_ne_bytes();
                    let ip = Ipv4Addr::new(b[0], b[1], b[2], b[3]);
                    if !ip.is_loopback()
                        && !ip.is_unspecified()
                        && !(ip.octets()[0] == 169 && ip.octets()[1] == 254)
                    {
                        out.push(ip);
                    }
                }
                ua = (*ua).Next;
            }
            cur = (*cur).Next;
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// 诊断：当前绑了哪几张网卡（逗号分隔）。
pub fn bound_ip() -> String {
    let b = STATS.lock().unwrap().bound.clone();
    if b.is_empty() {
        "（还没起）".into()
    } else {
        b
    }
}

#[cfg(target_os = "windows")]
fn thread_main(ip: Ipv4Addr) -> Result<(), String> {
    unsafe {
        let mut wsa: WinSock::WSADATA = std::mem::zeroed();
        if WinSock::WSAStartup(0x0202, &mut wsa) != 0 {
            return Err("WSAStartup 失败".into());
        }
    }
    unsafe {
        let s = WinSock::socket(WinSock::AF_INET as i32, WinSock::SOCK_RAW as i32, WinSock::IPPROTO_IP as i32);
        if s == WinSock::INVALID_SOCKET {
            return Err("建 raw socket 失败（需要管理员）".into());
        }

        // 收超时 500 ms：只为让 `stop()` 能及时退出（阻塞在 `recvfrom` 上没有包就永远醒不来）。
        //
        // **2026-11-27 那两条「设了就没下行」的结论作废**：2026-12-11 查明下行是防火墙
        // 按程序拦的（ADR-0171 §2），与 `SO_RCVTIMEO` / `SO_RCVBUF` 都无关。
        let tmo: u32 = 500;
        let _ = WinSock::setsockopt(
            s,
            SOL_SOCKET_I,
            SO_RCVTIMEO_I,
            &tmo as *const u32 as *const u8,
            4,
        );

        // 接收缓冲给到 8 MB（ADR-0204 §10）。丢帧的直接来源就是内核把这个 raw socket 的
        // 缓冲填满：首领战一爆发每帧十几个包，再赶上 `300` 那种 36 KB 的整包就会溢出，
        // 我们又不重传，丢了就永久少算 —— 2026-12-13 22:38 那局对领袖少算 3~9% 怀疑就是它。
        let rcvbuf: u32 = 8 * 1024 * 1024;
        WinSock::setsockopt(
            s,
            SOL_SOCKET_I,
            SO_RCVBUF_I,
            &rcvbuf as *const u32 as *const u8,
            4,
        );

        let mut addr: WinSock::SOCKADDR_IN = std::mem::zeroed();        addr.sin_family = WinSock::AF_INET as u16;
        addr.sin_port = 0;
        addr.sin_addr.S_un.S_addr = u32::from_ne_bytes(ip.octets());
        if WinSock::bind(
            s,
            &addr as *const _ as *const WinSock::SOCKADDR,
            std::mem::size_of::<WinSock::SOCKADDR_IN>() as i32,
        ) != 0
        {
            WinSock::closesocket(s);
            return Err(format!("bind {ip} 失败（需要管理员）"));
        }
        // ⚠ 临时调试：确认真绑到了哪
        {
            let mut local: WinSock::SOCKADDR_IN = std::mem::zeroed();
            let mut llen = std::mem::size_of::<WinSock::SOCKADDR_IN>() as i32;
            let rc2 = WinSock::getsockname(
                s,
                &mut local as *mut _ as *mut WinSock::SOCKADDR,
                &mut llen,
            );
            let b = local.sin_addr.S_un.S_addr.to_ne_bytes();
            eprintln!(
                "[dbg] bind 结果 rc={rc2} -> {}.{}.{}.{} family={} len={llen}",
                b[0], b[1], b[2], b[3], local.sin_family
            );
        }

        let on = RCVALL_ON;
        let mut ret = 0u32;
        let rc = WinSock::WSAIoctl(
            s,
            SIO_RCVALL,
            &on as *const u32 as *const core::ffi::c_void,
            4,
            std::ptr::null_mut(),
            0,
            &mut ret,
            std::ptr::null_mut(),
            None,
        );
        if rc != 0 {
            WinSock::closesocket(s);
            return Err("SIO_RCVALL 失败（需要管理员）".into());
        }
        eprintln!("[dbg] SIO_RCVALL rc={rc} ret={ret}");

        let mut buf = vec![0u8; 65536];
        let mut streams: HashMap<StreamKey, Stream> = HashMap::new();
        let my_ip = u32::from_be_bytes(ip.octets());
        while RUNNING.load(Ordering::SeqCst) {
            // 用 `recvfrom`（`recv` 也行；2026-11-27 那条「Rust 只收到出站」的结论与这两个 API
            // 无关 —— 真正的原因是防火墙没给这个 exe 放行，见 ADR-0171 §2）。
            let n = WinSock::recvfrom(
                s,
                buf.as_mut_ptr() as *mut u8,
                buf.len() as i32,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
            if n <= 0 {
                continue; // 超时 / 错误：下一轮看 RUNNING
            }
            PKTS.fetch_add(1, Ordering::Relaxed);
            let pkt = &buf[..n as usize];
            // ⚠ 临时调试：连解析都没过的包长什么样
            if PKTS.load(Ordering::Relaxed) <= 60 {
                let head = &pkt[..pkt.len().min(16)];
                eprintln!(
                    "[raw] {}B first={:02x} p9={} {}",
                    pkt.len(),
                    pkt[0],
                    pkt.get(9).copied().unwrap_or(0),
                    head.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ")
                );
            }
            if let Some((key, seq, payload)) = parse_tcp(pkt) {
                let (src, _, dst, _) = key;
                // 入站 / 出站各记一笔：`tcp_in > 0` 就证明防火墙规则生效了（ADR-0171）
                if dst == my_ip {
                    TCP_IN.fetch_add(1, Ordering::Relaxed);
                } else if src == my_ip {
                    TCP_OUT.fetch_add(1, Ordering::Relaxed);
                }
                // ⚠ 临时调试：把最先收到的几十个包打出来，看下行到底在不在
                if PKTS.load(Ordering::Relaxed) <= 60 {
                    eprintln!("[dbg] {:<26} {:>6}B", stream_label(key), payload.len());
                }
                // **只处理对局连接**。`recv` 循环越轻，`300` 那种「36 KB / 26 个段」的
                // 瞬间爆发越不至于把内核缓冲挤爆 —— 2026-11-27 实机就是被无关的 TLS / HTTP 流
                // 拖慢了循环，导致下行流开头整段丢失（`帧分布 1×7 311×2 337×6 371×6` 全是上行）。
                //
                // 端口 `6100`/`6101` 都是实测出来的（2026-12-02 起现行是 `6100`）；
                // `6001` 是匹配 / 选策略那一段，那里没有 `300`。形状判定（`guess_ours` / `align`）
                // 仍然保留做双保险。
                let (_, sp, _, dp) = key;
                // 对局服 + 匹配服都收：`802`（本局全量同步）在匹配服上，比 `300` 早几分钟，
                // 而「上/下」这两格只统计对局服 —— 它们说的是「这一局还活着吗」。
                let is_game = GAME_PORTS.contains(&sp) || GAME_PORTS.contains(&dp);
                let is_match = MATCH_PORTS.contains(&sp) || MATCH_PORTS.contains(&dp);
                if !is_game && !is_match {
                    continue;
                }
                if is_game {
                    // 对局还活着的最新证据（结束判定只看这一格）
                    LAST_GAME_MS.store(now_millis(), Ordering::Relaxed);
                    if GAME_PORTS.contains(&sp) {
                        DOWN.fetch_add(1, Ordering::Relaxed);
                    } else {
                        UP.fetch_add(1, Ordering::Relaxed);
                    }
                }
                let st = streams.entry(key).or_insert_with(|| {
                    STATS.lock().unwrap().streams += 1;
                    Stream::default()
                });
                st.feed(seq, payload);
                loop {
                    let fr = st.pop_frame();
                    // 判定发生在 `pop_frame` 里：一旦认出来就计一次（认出了但断不开也要能看见）
                    if st.ours == Some(true) && !st.counted {
                        st.counted = true;
                        STATS.lock().unwrap().ours += 1;
                    }
                    let Some(frame) = fr else { break };
                    // 上行原始帧取证（ADR-0204 §9）：客户端 → 服务端的 step action 里带着**本机算的伤害**。
                    // 上行消息是 `AutoChessBattleSceneActionUp { seq:int32, uidIndex:u8, actions:List }`，
                    // 每个 action 是 `{ operate:int32, paramList:List<int> }`（`AutoChessBattleStepActionData.Write`
                    // 在 RVA `0x0214ba00`）。count 的宽度（`WriteList2` 写 ushort）还没实机核过，
                    // 所以先把**不认识的上行帧**原样留一份，离线再解 —— 按 id 去重，每个 id 最多 3 条。
                    if is_game && !GAME_PORTS.contains(&sp) && frame.0 == ID_USE_EQUIP {
                        on_use_equip(&frame.1);
                    }
                    if is_game && !GAME_PORTS.contains(&sp) && frame.0 == ID_STEP_ACTION {
                        on_step_action(&frame.1);
                    }
                    if is_game && !GAME_PORTS.contains(&sp)
                        && frame.0 != ID_STEP_ACTION
                        && !KNOWN_IDS.contains(&frame.0)
                    {
                        note_up_raw(frame.0, &frame.1);
                    }
                    // 匹配服的逐帧取证（只写在匹配服那几条流上）
                    if is_match {
                        log_match_frame(key, frame.0, &frame.1);
                    }
                    let mut sts = STATS.lock().unwrap();
                    sts.frames += 1;
                    *sts.ids.entry(frame.0).or_insert(0) += 1;
                    // 记下「哪条流被认成了我们的」——端口会变，出问题先看这一格
                    if sts.last_stream.is_empty() || stream_label(key) != sts.last_stream {
                        sts.last_stream = stream_label(key);
                    }
                    drop(sts);
                    if frame.0 == ID_ALL_STATE_SYNC {
                        match decode_300(&frame.1) {
                            Ok(scene) => {
                                // **先落盘再存内存**：一局 40 分钟才来一次 `300`，内存里那份
                                // 一旦被下次重启冲掉就再也拿不到了（2026-11-27 就丢过一局）。
                                save_scene(&scene);
                                // 新的一局：清掉上一局的悬赏候选（`save_scene` 已撤 `ended.json`）
                                if let Some(d) = out_dir() {
                                    let _ = std::fs::remove_file(d.join("bounty.json"));
                                }
                                *SCENE.lock().unwrap() = Some(scene);
                                // 新的一局：商店跟踪器的「上一版 refreshSeq」与没配完的买入不能带过去。
                                // 事件队列也清掉 —— 记录本稍后按新 seed 换书时，不再动它
                                //（那会把 300 之后、第一次 poll 之前的新局事件一起抹掉）。
                                reset_shop_tracker();
                                clear_shop_events();
                                let mut sts = STATS.lock().unwrap();
                                sts.syncs += 1;
                                sts.last_error.clear();
                            }
                            Err(e) => {
                                // 解不开也要留证据（原始字节），不然这一局只能等下一局重来
                                save_raw_300(&frame.1);
                                STATS.lock().unwrap().last_error = e;
                            }
                        }
                    } else if frame.0 == ID_CHANGE_STATUS {
                        on_302(&frame.1);
                        on_302_shop(&frame.1);
                    } else if frame.0 == ID_SP_PICK {
                        on_332(&frame.1);
                    } else if is_leak_frame(frame.0) {
                        append_leak(frame.0, &frame.1);
                    } else if frame.0 == ID_MATCH_SYNC {
                        on_802(&frame.1);
                    } else if frame.0 == ID_PREP_STATUS_DN {
                        on_shop_status(&frame.1);
                    } else if frame.0 == ID_PREP_STATUS_RESP {
                        on_shop_buy_response(&frame.1);
                    } else if is_game && !GAME_PORTS.contains(&sp) && frame.0 == ID_SHOP_REFRESH {
                        on_shop_refresh_up();
                    } else if is_game && !GAME_PORTS.contains(&sp) && frame.0 == ID_SHOP_BUY {
                        on_shop_buy(&frame.1);
                    } else if is_game && !GAME_PORTS.contains(&sp) && frame.0 == ID_DESTROY_CHESS {
                        on_shop_destroy(&frame.1);
                    }
                }
            }
        }
        WinSock::closesocket(s);
        Ok(())
    }
}

/// **上行原始帧取证**（ADR-0204 §9）：把不认识的上行帧留一份十六进制，离线按
/// `AutoChessBattleSceneActionUp` 的布局解（`seq:int32 / uidIndex:u8 / actions:List`，
/// 每个 action = `operate:int32 + paramList:List<int>`）。
///
/// 为什么只留「不认识」的 id：已知的那些（`337` / `369` …）都有各自的解码器，没必要再占日志；
/// 而 step action 那条（每帧一次、带着本机算的伤害）目前还没对上号。按 id 去重，每个 id 最多 3 条，
/// 5 s 内不重复写 —— 一局下来最多几十行。
#[cfg(target_os = "windows")]
fn note_up_raw(id: u32, body: &[u8]) {
    static SEEN: Mutex<Option<HashMap<u32, (u32, u64)>>> = Mutex::new(None);
    let now = now_millis();
    let mut g = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let map = g.get_or_insert_with(HashMap::new);
    // 上限兜底：真遇到「每帧一个新 id」的怪流量也不至于把日志刷爆
    if map.len() > 64 && !map.contains_key(&id) {
        return;
    }
    let e = map.entry(id).or_insert((0, 0));
    if e.0 > 0 && (now.saturating_sub(e.1) < 5_000 || e.0 >= 3) {
        return;
    }
    e.0 += 1;
    e.1 = now;
    let hex: String = body.iter().take(160).map(|b| format!("{b:02x}")).collect();
    crate::log_boot(&format!("[upraw] id={id} len={} hex={hex}", body.len()));
}

// ---------------------------------------------------------------------------
// 上行 step action：对领袖的每一击（ADR-0204 §9）
// ---------------------------------------------------------------------------

/// `341`：上行 **step action 批**（`AutoChessBattleSceneActionUp`）。
///
/// 2026-12-13 21:5x 那局从 `[upraw]` 的十六进制里解出来的布局（**大端**）：
///
/// ```text
/// seq:i32   uid:u8   n:u16
/// 每个 action： operate:u8   k:u16   k × i32
/// ```
///
/// `operate == 3` 就是「领袖挨了一下」，参数是
/// `[伤害, attackerInstId, damageSrc, playerIndex]`（`AutoChessStepModeManager._OnBossEnemyTakeDamage`
/// 造的，RVA `0x00c399f0`）。`attackerInstId` 与布阵里的 `chess[].inst` 同一套编号，
/// `damageSrc` 分档：`0 UNKNOWN / 1 CHAR / 2 TRAP / 3 NOSOURCE_CHAR`。
///
/// ⚠️ **单次 ≥ 300,000 的伤害游戏直接判无效**：`_OnBossEnemyTakeDamage` 里
/// `cmp ebp, 0x493e0 / jge` 之后走的是 `Modifier.Cancel`（RVA `0x951610`），
/// 那一拍既不记账也不会造 action —— 所以这里也按同一道阈值兜底（正常一帧都不该出现）。
const STEP_BIG_DAMAGE: i64 = 300_000;
const ID_STEP_ACTION: u32 = 341;

/// 一次「对领袖的伤害事件」按 `(player, attackerInstId)` 聚合后的一行。
#[derive(Clone, Debug, Default)]
pub struct BossHit {
    pub player: i32,
    pub inst: i32,
    pub damage: i64,
    pub hits: i64,
    /// 按 `damageSrc` 分桶（0 UNKNOWN / 1 CHAR / 2 TRAP / 3 NOSOURCE_CHAR）
    pub by_src: [i64; 4],
    /// 单次最大的一击
    pub max_hit: i32,
    /// 每击伤害直方图（桶边界见 [`HIT_EDGES`]，共 16 桶，最后一个是 `>= 20000`）
    pub buckets: [u64; 16],
}

/// 每击伤害的桶边界（16 个桶 = 15 个边界 + 溢出桶）。
pub const HIT_EDGES: [i32; 15] = [
    50, 100, 200, 400, 600, 800, 1200, 1600, 2000, 3000, 4000, 6000, 8000, 12000, 20000,
];

/// 一次伤害落在第几个桶。
pub fn hit_bucket(dmg: i32) -> usize {
    let mut i = 0;
    while i < HIT_EDGES.len() && dmg >= HIT_EDGES[i] {
        i += 1;
    }
    i
}

static BOSS_HITS: Mutex<Option<HashMap<(i32, i32), BossHit>>> = Mutex::new(None);
static STEP_FRAMES: AtomicU64 = AtomicU64::new(0);
static STEP_HITS: AtomicU64 = AtomicU64::new(0);
static STEP_BAD: AtomicU64 = AtomicU64::new(0);
/// 每种 `(operate, k)` 出现了多少次 —— 用来确认领袖伤害是不是只有 `op=3 k=4` 这一种形状。
static STEP_SHAPES: Mutex<Option<HashMap<(u8, u16), u64>>> = Mutex::new(None);
/// 每种形状留两条**样本参数**：确认 `1:5 / 11:3 / 12:5` 这些到底是不是伤害。
static SHAPE_SAMPLES: Mutex<Option<HashMap<(u8, u16), Vec<Vec<i32>>>>> = Mutex::new(None);
/// 抓包时见过的「TCP 空洞」（`seq > next`）次数 —— 丢帧的间接证据。
static TCP_GAPS: AtomicU64 = AtomicU64::new(0);
/// 见过多少「≥ 30 万、被游戏判无效」的击（正常恒 0；非 0 说明有东西没按预期被 Cancel）
static STEP_BIG: AtomicU64 = AtomicU64::new(0);

/// 取走并清空累计的「对领袖每一击」（`memrounds` 每拍取一次，按回合归并）。
pub fn take_boss_hits() -> Vec<BossHit> {
    let mut g = BOSS_HITS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(map) = g.as_mut() else {
        return Vec::new();
    };
    let mut v: Vec<BossHit> = map.drain().map(|(_, h)| h).collect();
    v.sort_by(|a, b| {
        a.player
            .cmp(&b.player)
            .then_with(|| b.damage.cmp(&a.damage))
            .then_with(|| a.inst.cmp(&b.inst))
    });
    v
}

/// `(帧数, 记下的击数, 解不开的帧数, ≥30 万被判无效的击数)` —— 只给诊断日志用。
pub fn step_stats() -> (u64, u64, u64, u64) {
    (
        STEP_FRAMES.load(Ordering::Relaxed),
        STEP_HITS.load(Ordering::Relaxed),
        STEP_BAD.load(Ordering::Relaxed),
        STEP_BIG.load(Ordering::Relaxed),
    )
}

#[cfg(target_os = "windows")]
fn be_i32(b: &[u8], o: usize) -> i32 {
    i32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

#[cfg(target_os = "windows")]
fn be_u16(b: &[u8], o: usize) -> usize {
    u16::from_be_bytes([b[o], b[o + 1]]) as usize
}

/// 解一帧 step action，把 `operate == 3` 的那些累进 [`BOSS_HITS`]。
#[cfg(target_os = "windows")]
fn on_step_action(body: &[u8]) {
    STEP_FRAMES.fetch_add(1, Ordering::Relaxed);
    let mut bad = false;
    // 这一帧里每种 `(operate, k)` 出现了几次：用来确认「领袖伤害是不是只有 op=3 k=4」，
    // 以及有没有别的形状被我们漏掉（2026-12-13 22:38 那局上行比面板少 3~9%，先排除这一项）。
    let mut shapes: HashMap<(u8, u16), u64> = HashMap::new();
    if body.len() >= 7 {
        let n = be_u16(body, 5);
        let mut o = 7usize;
        if n > 256 {
            bad = true;
        }
        for _ in 0..n.min(256) {
            if bad || o + 3 > body.len() {
                bad = true;
                break;
            }
            let op = body[o];
            let k = be_u16(body, o + 1);
            o += 3;
            if k > 64 || o + 4 * k > body.len() {
                bad = true;
                break;
            }
            *shapes.entry((op, k as u16)).or_insert(0) += 1;
            // 每条都留一份参数样本（除 `3:4` 这个已知形状）—— 用来确认别的 op 里有没有伤害。
            if !(op == 3 && k == 4) && k > 0 {
                let mut g = SHAPE_SAMPLES.lock().unwrap_or_else(|e| e.into_inner());
                let map = g.get_or_insert_with(HashMap::new);
                let e = map.entry((op, k as u16)).or_default();
                if e.len() < 2 {
                    e.push((0..k).map(|i| be_i32(body, o + 4 * i)).collect());
                }
            }
            if op == 3 && k == 4 {
                let dmg = be_i32(body, o) as i64;
                let inst = be_i32(body, o + 4);
                let src = be_i32(body, o + 8);
                let pl = be_i32(body, o + 12);
                if dmg >= STEP_BIG_DAMAGE {
                    // 游戏侧这一击已经被 `Modifier.Cancel` 判无效，正常情况下不会走到这里
                    STEP_BIG.fetch_add(1, Ordering::Relaxed);
                } else if inst >= 0 && dmg >= 0 && (0..=8).contains(&pl) {
                    // `pl == 0` / `inst == 0` 不再丢：那是「没归到玩家 / 没施放者」的击，
                    // 丢掉就等于把缺口留在账外（先记着，看它有多大）。
                    let mut g = BOSS_HITS.lock().unwrap_or_else(|e| e.into_inner());
                    let map = g.get_or_insert_with(HashMap::new);
                    let e = map.entry((pl, inst)).or_default();
                    e.player = pl;
                    e.inst = inst;
                    e.damage += dmg;
                    e.hits += 1;
                    if dmg as i32 > e.max_hit {
                        e.max_hit = dmg as i32;
                    }
                    e.buckets[hit_bucket(dmg as i32)] += 1;
                    e.by_src[if (0..4).contains(&src) { src as usize } else { 0 }] += dmg;
                    STEP_HITS.fetch_add(1, Ordering::Relaxed);
                }
            }
            o += 4 * k;
        }
    } else {
        bad = true;
    }
    if bad {
        STEP_BAD.fetch_add(1, Ordering::Relaxed);
    }
    if !shapes.is_empty() {
        let mut g = STEP_SHAPES.lock().unwrap_or_else(|e| e.into_inner());
        let map = g.get_or_insert_with(HashMap::new);
        for (k, v) in shapes {
            *map.entry(k).or_insert(0) += v;
        }
    }
}

/// 每种 `(operate, k)` 的累计次数（降序，最多 `n` 项）—— 只给诊断日志用。
pub fn step_shapes(n: usize) -> Vec<((u8, u16), u64)> {
    let g = STEP_SHAPES.lock().unwrap_or_else(|e| e.into_inner());
    let Some(map) = g.as_ref() else {
        return Vec::new();
    };
    let mut v: Vec<((u8, u16), u64)> = map.iter().map(|(k, c)| (*k, *c)).collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    v.truncate(n);
    v
}

/// 每种形状的样本参数（每形状最多两条）—— 用来判断「别的 op 里有没有伤害」。
pub fn shape_samples() -> Vec<((u8, u16), Vec<Vec<i32>>)> {
    let g = SHAPE_SAMPLES.lock().unwrap_or_else(|e| e.into_inner());
    let Some(map) = g.as_ref() else {
        return Vec::new();
    };
    let mut v: Vec<((u8, u16), Vec<Vec<i32>>)> =
        map.iter().map(|(k, s)| (*k, s.clone())).collect();
    v.sort_by_key(|(k, _)| *k);
    v
}

/// TCP 空洞次数（丢帧的间接证据）。
pub fn tcp_gaps() -> u64 {
    TCP_GAPS.load(Ordering::Relaxed)
}

// ---------------------------------------------------------------------------
// 以太网 / IPv4 / TCP 拆包
// ---------------------------------------------------------------------------
type StreamKey = (u32, u16, u32, u16);

/// 一条流的 `"src:sport>dst:dport"`（诊断用；`u32` 是网络序转来的，`to_be_bytes` 还原）。
fn stream_label(key: StreamKey) -> String {
    let (s, sp, d, dp) = key;
    let ip = |v: u32| {
        let b = v.to_be_bytes();
        format!("{}.{}.{}.{}", b[0], b[1], b[2], b[3])
    };
    format!("{}:{}>{}:{}", ip(s), sp, ip(d), dp)
}

/// 从一个 IP 包里取出 (方向键, TCP seq, payload)。
///
/// **两种输入都要能吃**：raw socket（`SIO_RCVALL`）给的是**裸 IP 包**（首字节高 4 位 = 4），
/// 而 pcap / 抓包文件里是带 14 字节以太头的。所以**先按裸 IP 判**（`pkt[0] >> 4 == 4`），
/// 判不出再看以太头 —— 反过来会把「IP 头里第 12 字节恰好是 0x08」的包误当以太帧。
///
/// **不在这里按端口过滤**：对局的端口换过（2026-11-27 是 `6101`，2026-12-02 起是 `6100`），
/// 但**服务器 IP 每次都变**（`106.14.87.204` / `139.224.113.72`），而且匹配 / 选策略那一段
/// 连的是另一个端口（2026-11-27 实测见过 `:6001`，那里**没有** `300` —— 它是进对局那一刻才发的）。
/// 端口表由调用方的 [`GAME_PORTS`] 管；这里只看形状。
fn parse_tcp(pkt: &[u8]) -> Option<(StreamKey, u32, &[u8])> {
    if pkt.len() < 20 {
        return None;
    }
    let ip = if pkt[0] >> 4 == 4 {
        pkt
    } else if pkt.len() > 14 && pkt[12] == 0x08 && pkt[13] == 0x00 {
        &pkt[14..]
    } else {
        return None;
    };
    if ip.is_empty() || ip[0] >> 4 != 4 || ip[9] != 6 {
        return None;
    }
    let ihl = ((ip[0] & 0x0F) as usize) * 4;
    if ip.len() < ihl + 20 {
        return None;
    }
    let src = u32::from_be_bytes([ip[12], ip[13], ip[14], ip[15]]);
    let dst = u32::from_be_bytes([ip[16], ip[17], ip[18], ip[19]]);
    let tcp = &ip[ihl..];
    let sport = u16::from_be_bytes([tcp[0], tcp[1]]);
    let dport = u16::from_be_bytes([tcp[2], tcp[3]]);
    let doff = ((tcp[12] >> 4) as usize) * 4;
    if tcp.len() < doff {
        return None;
    }
    let seq = u32::from_be_bytes([tcp[4], tcp[5], tcp[6], tcp[7]]);
    Some(((src, sport, dst, dport), seq, &tcp[doff..]))
}

/// 已经见过的协议 ID（2026-11-27 的两局实测）。用来判「这条流像不像我们的协议」。
const KNOWN_IDS: &[u32] = &[
    1, 2, 300, 302, 306, 310, 315, 317, 320, 323, 328, 332, 337, 339, 348, 354, 364, 366, 367, 369,
    371, 376, 379,
];

// ---------------------------------------------------------------------------
// 一条 TCP 流：按 seq 拼字节 + 断帧
// ---------------------------------------------------------------------------

#[derive(Default)]
struct Stream {
    /// 还没被断帧消费掉的字节（从 `next` 这个 seq 开始）
    buf: Vec<u8>,
    next: Option<u32>,
    /// 乱序到达的包（seq → 字节），等前面的补齐再灌进 `buf`
    pending: std::collections::BTreeMap<u32, Vec<u8>>,
    /// 这条流像不像我们的协议（`None` = 头 8 字节还没凑齐，判不了）
    ///
    /// 为什么不在 `parse_tcp` 里按端口筛：端口换过（`6101` → `6100`），服务器 IP 也每次都变，
    /// 而且匹配 / 选策略那一段连的是别的端口 —— 端口表放 [`GAME_PORTS`]，这里按形状认。
    ours: Option<bool>,
    /// 已经计进 `STATS.ours` 了吗（同一条流只计一次）
    counted: bool,
}

impl Stream {
    /// 头 8 字节像不像 `[u32 体长][u32 消息号]`。
    ///
    /// 判据很硬：TLS 的 `17 03 …` 当长度是 3.8 亿、HTTP 的 `GET ` 当长度是 11 亿 ——
    /// 都超过 `MAX_BODY`；而我们的帧头长度是几百到几万，消息号是三位数。
    fn guess_ours(&self) -> bool {
        self.frame_ok(0)
    }

    /// 这一段（偏移 `off` 起）像不像一个帧头。
    fn frame_ok(&self, off: usize) -> bool {
        if off + 8 > self.buf.len() {
            return false;
        }
        let len = u32::from_be_bytes([
            self.buf[off],
            self.buf[off + 1],
            self.buf[off + 2],
            self.buf[off + 3],
        ]) as usize;
        let id = u32::from_be_bytes([
            self.buf[off + 4],
            self.buf[off + 5],
            self.buf[off + 6],
            self.buf[off + 7],
        ]);
        len <= MAX_BODY && (KNOWN_IDS.contains(&id) || (id > 0 && id < 10_000))
    }

    /// 在缓冲里滑窗找一个**像帧头**的偏移，把前面的垃圾丢掉。
    ///
    /// **为什么需要**：`300` 是 36 KB、跨约 26 个段，在进局那一刻**极短时间爆发**。
    /// `SIO_RCVALL` 在爆发瞬间可能漏掉最前面几个段 —— 于是缓冲不是从帧边界开始，
    /// 而是从 `300` 的中间开始：`guess_ours` 判 false 会整条流丢掉。
    ///
    /// **别要求「连续两帧都合法」**（2026-11-27 实机教训）：下行流的头一帧就是 36 KB 的 `300`，
    /// 而缓冲才攒了 64 字节时**不可能**同时容下两帧 —— 那样对齐永远失败，结果就是
    /// `ours=1`（只认出上行流）、`帧分布 1×7 311×2 337×6 371×6`（全是上行消息号），
    /// 下行流整条被扔。所以只要求**一帧合法**，靠 `KNOWN_IDS` + `MAX_BODY` 把误判压住。
    fn align(&mut self) -> bool {
        let n = self.buf.len();
        for off in 1..n.saturating_sub(8) {
            if !self.frame_ok(off) {
                continue;
            }
            self.buf.drain(..off);
            // `buf` 的第一字节对应 `next` 这个 seq，丢掉 off 字节就要把 `next` 一起推
            self.next = self.next.map(|s| s.wrapping_add(off as u32));
            return true;
        }
        false
    }

    fn feed(&mut self, seq: u32, data: &[u8]) {
        if data.is_empty() || self.ours == Some(false) {
            return;
        }
        let next = match self.next {
            Some(n) => n,
            None => {
                self.next = Some(seq);
                seq
            }
        };
        // 完全落在已消费区间里的重传
        if seq.wrapping_add(data.len() as u32) <= next && seq != next {
            return;
        }
        if seq > next {
            // 前面缺了一段：这条是「空洞之后的包」，丢帧的间接证据（TCP 重传会补上，但补不上就永久少一段）
            TCP_GAPS.fetch_add(1, Ordering::Relaxed);
            self.pending.insert(seq, data.to_vec());
            return;
        }
        // seq <= next：跳过前缀重复的那一段
        let skip = next.wrapping_sub(seq) as usize;
        if skip < data.len() {
            self.buf.extend_from_slice(&data[skip..]);
            self.next = Some(next.wrapping_add((data.len() - skip) as u32));
        }
        // 把刚接上的乱序包灌进来
        loop {
            let n = match self.next {
                Some(n) => n,
                None => break,
            };
            if let Some(d) = self.pending.remove(&n) {
                self.buf.extend_from_slice(&d);
                self.next = Some(n.wrapping_add(d.len() as u32));
            } else {
                break;
            }
        }
        // 防内存膨胀：断帧之后仍没消费掉的（半帧）留 2 MB 就够
        if self.buf.len() > 8 * MAX_BODY {
            self.buf.clear();
        }
    }

    /// 从头部切出一个完整帧 `(消息号, 体)`。
    fn pop_frame(&mut self) -> Option<(u32, Vec<u8>)> {
        // 头 8 字节一到就判一次「这条是不是我们的」——不是就把缓冲扔掉，别白占内存
        if self.ours.is_none() {
            if self.buf.len() < 8 {
                return None;
            }
            if self.guess_ours() {
                self.ours = Some(true);
            } else if self.buf.len() >= 64 && self.align() {
                self.ours = Some(true);
            } else if self.buf.len() > 512 * 1024 {
                // 攒到 512 KB 还对不上帧头：真不是我们的协议，别白占内存
                self.ours = Some(false);
                self.buf.clear();
                return None;
            } else {
                return None; // 再等等：`300` 那一帧要 36 KB，缓冲常常得攒到几十 KB 才对得上
            }
        }
        if self.buf.len() < 8 {
            return None;
        }
        let len = u32::from_be_bytes([self.buf[0], self.buf[1], self.buf[2], self.buf[3]]) as usize;
        let id = u32::from_be_bytes([self.buf[4], self.buf[5], self.buf[6], self.buf[7]]);
        if len > MAX_BODY || 8 + len > self.buf.len() {
            return None;
        }
        let body = self.buf[8..8 + len].to_vec();
        self.buf.drain(..8 + len);
        Some((id, body))
    }
}

// ---------------------------------------------------------------------------
// `300` 的解码（与 `scripts/decode_ark_frames.py` 同一套宽度）
// ---------------------------------------------------------------------------

struct R<'a> {
    b: &'a [u8],
    p: usize,
}

impl<'a> R<'a> {
    fn new(b: &'a [u8]) -> Self {
        Self { b, p: 0 }
    }
    fn need(&self, n: usize) -> Result<(), String> {
        if self.p + n > self.b.len() {
            return Err(format!("越界：要 {n} 字节，只剩 {}", self.b.len() - self.p));
        }
        Ok(())
    }
    fn u8(&mut self) -> Result<u8, String> {
        self.need(1)?;
        let v = self.b[self.p];
        self.p += 1;
        Ok(v)
    }
    fn u16(&mut self) -> Result<u16, String> {
        self.need(2)?;
        let v = u16::from_be_bytes([self.b[self.p], self.b[self.p + 1]]);
        self.p += 2;
        Ok(v)
    }
    fn i64(&mut self) -> Result<i64, String> {
        self.need(8)?;
        let mut a = [0u8; 8];
        a.copy_from_slice(&self.b[self.p..self.p + 8]);
        self.p += 8;
        Ok(i64::from_be_bytes(a))
    }
    fn i32(&mut self) -> Result<i32, String> {
        self.need(4)?;
        let v = i32::from_be_bytes([
            self.b[self.p],
            self.b[self.p + 1],
            self.b[self.p + 2],
            self.b[self.p + 3],
        ]);
        self.p += 4;
        Ok(v)
    }
    fn varint(&mut self) -> Result<u64, String> {
        let mut shift = 0u32;
        let mut val = 0u64;
        loop {
            self.need(1)?;
            let b = self.b[self.p];
            self.p += 1;
            val |= ((b & 0x7F) as u64) << shift;
            shift += 7;
            if b & 0x80 == 0 {
                return Ok(val);
            }
            if shift > 63 {
                return Err("varint 过长".into());
            }
        }
    }
    fn string(&mut self) -> Result<String, String> {
        let n = self.u16()? as usize;
        self.need(n)?;
        let s = String::from_utf8_lossy(&self.b[self.p..self.p + n]).into_owned();
        self.p += n;
        Ok(s)
    }
    /// **固定 4 字节**的 varint（低 7 位一组，**不看最高位停止**）。
    ///
    /// `300` 的 `stageSeed` 就是这么写的。旧样本 `d6 b9 c6 6b` 恰好在第 4 字节高位为 0，
    /// 按变长读也会停在那里 —— 于是这个坑被藏了很久；换成 `70 ac 7f e1` + `04`(=uidIndex)
    /// 之后，变长读会**多吃掉** `04`，整帧错位（2026-11-27 实机读出 25448 这种天文长度才炸）。
    fn varint4(&mut self) -> Result<u32, String> {
        self.need(4)?;
        let mut v = 0u32;
        for i in 0..4 {
            v |= ((self.b[self.p + i] & 0x7F) as u32) << (7 * i);
        }
        self.p += 4;
        Ok(v)
    }
    fn rest(&self) -> usize {
        self.b.len() - self.p
    }
}

/// `302.specialPreparation` 解出来的那一屏（还没拼上种子）。
#[derive(Clone, Debug, Default)]
struct SpPayload {
    round: i32,
    slots: Vec<NetBountySlot>,
    picks: Vec<NetBountyPick>,
    sp_id: String,
    fin_ts: i64,
}

/// 解 `302 ChangeStatusDn` 的 `specialPreparation`（ADR-0061）。
///
/// 线上形状（2026-11-28 从 R3 / R9 / R11 三帧钉出来，逐字段与 `Read()` 对过）：
///
/// ```text
/// u8  obUidIndex · u8 state · u8 round · i64 forceEndTs
/// u16 人数 + 每人 14 字节（与 `310` 的元素同构）
/// u16 roundEnemies 计数          ← 只有 = 0 时才敢往下读（元素宽度未定）
/// u16 presence                   1 = 有内容（**u16，不是 u8**）
/// u16 n + n × { string unitId, u8 slotId, u8 price }
/// u16 m + m × { u8 uidIndex, u8 choice }
/// string spId · i64 finTs · u8 currQueueIndex · u8 isCoopSelection
/// ```
///
/// `roundEnemies` 非空时返回 `None`（这一帧不在可解范围，不是错误）。
fn decode_302_sp(body: &[u8]) -> Result<Option<SpPayload>, String> {
    let mut r = R::new(body);
    r.u8()?; // obUidIndex
    let _state = r.u8()?;
    let round = r.u8()? as i32;
    r.i64()?; // forceEndTs
    let players = r.u16()?;
    if players > 8 {
        return Err(format!("runtimePlayers 计数不合理：{players}"));
    }
    for _ in 0..players {
        r.u8()?;
        r.u8()?;
        r.u8()?;
        r.u8()?;
        r.u16()?;
        r.u8()?;
        r.u8()?;
        r.u8()?;
        r.u8()?;
        r.i32()?;
    }
    let round_enemies = r.u16()?;
    if round_enemies != 0 {
        return Ok(None);
    }
    let presence = r.u16()?;
    if presence != 1 {
        return Ok(Some(SpPayload {
            round,
            ..Default::default()
        }));
    }
    let mut slots = Vec::new();
    for _ in 0..r.u16()? {
        slots.push(NetBountySlot {
            unit_id: r.string()?,
            slot_id: r.u8()? as i32,
            price: r.u8()? as i32,
        });
    }
    let mut picks = Vec::new();
    for _ in 0..r.u16()? {
        let uid_index = r.u8()? as i32;
        let ch = r.u8()? as i32;
        picks.push(NetBountyPick {
            uid_index,
            choice: if ch >= 128 { ch - 256 } else { ch },
        });
    }
    let sp_id = r.string()?;
    let fin_ts = r.i64()?;
    r.u8()?; // currQueueIndex
    r.u8()?; // isCoopSelection
    if fin_ts != 0 && !(1_600_000_000 < fin_ts && fin_ts < 2_200_000_000) {
        return Err(format!("finTs 不合理：{fin_ts}（分帧错位）"));
    }
    if slots.len() > 16 {
        return Err(format!("候选数不合理：{}", slots.len()));
    }
    Ok(Some(SpPayload {
        round,
        slots,
        picks,
        sp_id,
        fin_ts,
    }))
}

/// 解 `332 SpPreparationPickDn` 的 `updateInfo`（实测 11 字节）：
/// `u8 uidIndex · i8 choice · i64 finTs · u8 currQueueIndex`。
fn decode_332_pick(body: &[u8]) -> Result<(i32, i32, i64), String> {
    let mut r = R::new(body);
    let uid_index = r.u8()? as i32;
    let ch = r.u8()? as i32;
    let choice = if ch >= 128 { ch - 256 } else { ch };
    let fin_ts = r.i64()?;
    r.u8()?; // currQueueIndex
    Ok((uid_index, choice, fin_ts))
}

/// 解一帧 `300`。字段顺序与宽度全部来自 `Read()` 实测（研究文档 §4/§5）。
pub fn decode_300(body: &[u8]) -> Result<NetScene, String> {
    let mut r = R::new(body);
    let mode_id = r.string()?;
    let stage_id = r.string()?;
    let boss_id = r.string()?;
    let hidden_boss_id = r.string()?;
    let stage_seed = r.varint4()? as i32;
    let self_index = r.varint()? as i32;
    let mut banned_bonds = Vec::new();
    for _ in 0..r.u16()? {
        banned_bonds.push(r.string()?);
    }

    let mut players = Vec::new();
    for _ in 0..r.u16()? {
        let uid = r.string()?;
        let index = r.varint()? as i32;
        // squad：每人 84 枚左右。头两个串是 `chessId / charId`，其余跳过 —— 只留**自选（DIY）**
        // 那几条：它们的 `charId` 在静态数据里是空的，只有这份 squad 说得出是哪个干员（ADR-0115）。
        let mut diy: Vec<NetSquadUnit> = Vec::new();
        for _ in 0..r.u16()? {
            let chess_id = r.string()?;
            let char_id = r.string()?;
            for _ in 0..4 {
                r.string()?; // tmplId / cultivateEffectId / currentEquip / skinId
            }
            r.varint()?; // type
            r.varint()?; // potentialRank
            r.varint()?; // skillIndex
            for _ in 0..r.u16()? {
                r.string()?; // bondList
            }
            r.u8()?; // isBanned
            if chess_id.contains("_diy") && !char_id.is_empty() {
                diy.push(NetSquadUnit { chess_id, char_id });
            }
        }
        let band_id = r.string()?;
        // cardInfo
        let nick = r.string()?;
        for _ in 0..5 {
            r.string()?; // nickNumber / avatarType / avatarId / secretary / secretarySkinId
        }
        r.u8()?; // secretarySkinSp
        r.varint()?; // level
        r.string()?; // nameCardSkin
        r.varint()?; // nameCardSkinTmpl
        let _auto_chess_skin = r.string()?;
        // 这两格在 `bannedUnits` 的 Read 里，字段表解释不了（实测 P1=13、其余 0；
        // 串值形如 ac_n_initial / ac_s_closur / ac_n_iron）。原样跳过，不当已知。
        r.u8()?;
        let _banned_skin = r.string()?;
        let mut banned_units = Vec::new();
        for _ in 0..r.u16()? {
            let bond_id = r.string()?;
            let mut ids = Vec::new();
            for _ in 0..r.u16()? {
                ids.push(r.u16()?);
            }
            banned_units.push(NetBannedUnit {
                bond_id,
                chess_identifiers: ids,
            });
        }
        players.push(NetPlayer {
            index,
            uid,
            band_id,
            nick,
            banned_units,
            diy,
        });
    }

    // sceneDetail 的头四个字段（与 `302` 同一个类）
    let _ob_uid_index = r.varint()?;
    let state = r.varint()? as i32;
    let round = r.varint()? as i32;
    let _force_end_ts = r.i64()?;

    // enemyTypes 钉在体的末尾：`u16 n` + n 个全大写串
    let enemy_types = decode_enemy_types_tail(body);

    Ok(NetScene {
        mode_id,
        stage_id,
        boss_id,
        hidden_boss_id,
        stage_seed,
        self_index,
        banned_bonds,
        enemy_types,
        players,
        state,
        round,
        got_at: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
        src: "net".into(),
    })
}

/// 从体尾巴倒着找 `enemyTypes`（`u16 n` + n 个全大写串，恰好消费到结尾）。
fn decode_enemy_types_tail(body: &[u8]) -> Vec<String> {
    if body.len() < 4 {
        return Vec::new();
    }
    let floor = body.len().saturating_sub(512);
    for pos in (floor..=body.len() - 2).rev() {
        let n = u16::from_be_bytes([body[pos], body[pos + 1]]) as usize;
        if !(1..=8).contains(&n) {
            continue;
        }
        let mut r = R::new(body);
        r.p = pos + 2;
        let mut names = Vec::new();
        let mut ok = true;
        for _ in 0..n {
            match r.string() {
                Ok(s) => names.push(s),
                Err(_) => {
                    ok = false;
                    break;
                }
            }
        }
        if ok
            && r.rest() == 0
            && names.iter().all(|s| {
                !s.is_empty()
                    && s.chars().all(|c| c.is_ascii_uppercase() || c == '_')
            })
        {
            return names;
        }
    }
    Vec::new()
}

/// 命令 `net_state` 的返回形状：正在跑吗 + 最近一份 `300` + 计数。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetState {
    pub running: bool,
    /// 最近一份「机变 / 悬赏决策」候选（ADR-0061；没到悬赏档 / 已结束 = `None`）
    pub bounty: Option<NetBounty>,
    pub scene: Option<NetScene>,
    pub stats: NetStats,
    /// 对局端口（前端对账用）
    pub port: u16,
    /// **这局结束了**（unix 秒；0 = 没有结束信号）。
    ///
    /// `300` 只在进局发一次，对局结束时服务端**不发任何消息** —— 所以采集端在 6101
    /// 断开 / 长时间无包时删掉 `scene.json` 并写这个 `ended.json`。前端看到它就把
    /// `HudRun` 里那些「本局字段」清掉，否则没开局时 HUD 还在显示上一局的首领 / 战场。
    pub ended_at: u64,
}

/// `ended.json` 的形状
#[derive(Debug, Deserialize)]
struct EndedMarker {
    at: u64,
}

/// 现在（unix 秒）。
fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// 这局结束了没有（unix 秒；0 = 没有结束信号）。
pub fn ended_at() -> u64 {
    out_dir()
        .and_then(|d| std::fs::read_to_string(d.join("ended.json")).ok())
        .and_then(|t| serde_json::from_str::<EndedMarker>(&t).ok())
        .map(|m| m.at)
        .unwrap_or(0)
}

/// 一次性拿全（前端每拍调一次就够，不用分三个命令）。
pub fn state() -> NetState {
    let scene = snapshot();
    NetState {
        running: running(),
        bounty: bounty_snapshot(&scene),
        scene,
        stats: stats(),
        port: GAME_PORT,
        ended_at: ended_at(),
    }
}

/// 最近一份「机变 / 悬赏决策」候选（采集端写的 `bounty.json`；ADR-0061）。
///
/// 两道闸门：
///   ① **必须有一局活着**（`scene` 为空 = 还没进局 / 已经结束）—— 否则上一局的 6 张会被
///      当成这一局的显示出来；
///   ② 种子要对得上（采集端在写的时候记下了当时那份 `scene.json` 的 `stageSeed`）。
fn bounty_snapshot(scene: &Option<NetScene>) -> Option<NetBounty> {
    let sc = scene.as_ref()?;
    let text = std::fs::read_to_string(out_dir()?.join("bounty.json")).ok()?;
    bounty_from_json(&text, sc.stage_seed)
}

/// `bounty.json` + 本局种子 → 候选（**纯函数**，`cargo test` 直接对拍）。
///
/// 种子对不上 = 上一局的候选，丢掉；没候选（`slots` 空）= 还没到悬赏档，也当没有。
fn bounty_from_json(text: &str, seed: i32) -> Option<NetBounty> {
    let b: NetBounty = serde_json::from_str(text).ok()?;
    if b.seed != 0 && seed != 0 && b.seed != seed {
        return None;
    }
    if b.slots.is_empty() {
        return None;
    }
    Some(b)
}

// ---------------------------------------------------------------------------
// 自动编排（ADR-0060）：`300` → 开内存扫描；对局结束 → 停
// ---------------------------------------------------------------------------
//
// 用户 2026-11-27：「我想将启动内存扫描的按钮去了，hud打开后，抓到新对局的300包后，自动开启
// 内存扫描，对局结束后，自动关闭。」
//
// 为什么放在 Rust 而不是前端：七个 HUD 窗口都会跑 `HudApp`，前端做就是七份同时触发
// `rounds_start`（而新一局必须 `force = true` 强制重扫 5 GB，七份 = 七次全扫）；而且 HUD
// 没开的时候（用户先开游戏、后开 HUD）也要能接上。一条线程、一处判断，没有竞态。
//
// 判断依据只有两个文件：
//   · `scene.json` —— 进局那一刻有、对局结束被删（所以「存在」= 这一局还活着）
//   · `ended.json` —— 对局结束那一刻写（下一局收到 `300` 时删）

/// 已经为哪个 `stageSeed` 自动开过扫描（0 = 还没为任何一局开过）。
///
/// 用种子而不是「收到 `300` 就开」：**重连会把同一条 `300` 重发一遍**，按条数算会每重连
/// 一次就重扫一次 5 GB。
static AUTO_SEED: AtomicI64 = AtomicI64::new(0);
/// 第一次看到「对局结束」的时刻（unix 秒；0 = 没有待处理的结束信号）。
static AUTO_ENDED_AT: AtomicU64 = AtomicU64::new(0);
/// 上一次「结束信号被内存读数否掉」写日志的时刻（限流：这条可能每 15 s 出现一次）。
static AUTO_IGNORE_LOG: AtomicU64 = AtomicU64::new(0);

/// 看到结束信号之后等多久再停扫描（秒）。
///
/// 为什么不能立刻停：`ended.json` 是采集端在「6101 断开」那一刻写的，而内存那边可能
/// 刚好还在 `state = 7 结算` —— `memrounds` 的落盘检查是每 0.5 s 一拍，实机观察落盘都在
/// 1 s 内，15 s 纯属宽裕。真要等这么久还没落盘，说明这局根本没走到结算（强退 / 掉线），
/// 再等也是白等。
const AUTO_STOP_GRACE_SECS: u64 = 15;

/// 起一条常驻线程做自动编排（`lib.rs::setup` 调一次，与 `start()` 解耦 —— 抓包重开时
/// 不该再起一条编排线程）。
pub fn spawn_auto(app: tauri::AppHandle) {
    std::thread::spawn(move || {
        let mut panicked = false;
        loop {
            std::thread::sleep(std::time::Duration::from_millis(1500));
            // **这条线程一旦 panic 就永远不再工作** —— 而 stderr 被 `CREATE_NO_WINDOW` 丢掉，
            // 用户只会看到「自动开扫再也不灵了」，什么都查不到（2026-11-28 01:02 那半小时
            // 就是这么怀疑的）。包一层：记一条、继续跑。
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| auto_once(&app)));
            if r.is_err() && !panicked {
                panicked = true;
                crate::log_boot("自动编排：这一拍 panic 了（已捕获，下一拍继续；不再重复记）");
            }
        }
    });
}

/// 自动编排这一拍该做什么（**纯函数**，`cargo test` 直接对拍）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutoAction {
    /// 什么都不做
    None,
    /// 抓到新的一局 → 开扫
    Start,
    /// 第一次看到「对局结束」→ 记下时刻，开始宽限计时
    NoteEnded,
    /// 宽限期过了还在跑 → 停扫，并清掉这一局的记号
    Stop,
    /// 采集端说结束了，但**内存还在读到对局中** → 这次结束信号是误判，撤掉它、继续扫
    IgnoreEnded,
}

/// 这些阶段说明「对局还活着」（`AutoChessGameStateType`）：特训备战 / 备战 / 作战 / 联防 /
/// 首领战，以及几种 waiting·restart。`7 结算` / `8 结束` 不在此列 —— 那才是真结束。
fn still_in_match(state: Option<i32>) -> bool {
    matches!(
        state,
        Some(2 | 3 | 4 | 5 | 6 | 100 | 101 | 102 | 103)
    )
}

/// 决策函数的全部输入（都从文件 / 原子变量里读，没有副作用 —— 好测）。
///
/// `mem_state` 是**内存扫描这一拍读到的阶段**（`None` = 读不到 / 没在扫）。
fn decide(
    capture_running: bool,
    scene_seed: Option<i32>,
    ended_at: u64,
    auto_seed: i64,
    auto_ended_at: u64,
    now: u64,
    mem_state: Option<i32>,
) -> AutoAction {
    // 抓包没跑 = 没有任何判断依据，别去动内存扫描那一路（它可能正由上一局用着）
    if !capture_running {
        return AutoAction::None;
    }
    // ① 新的一局：按 `stageSeed` 认。
    //
    // `stageSeed = 0` 是「`300` 收到了但种子没解出来」（解码器换过一版就会这样）——
    // 这种时候宁可不自动开扫，也不能拿 0 当键（否则每 1.5 s 都算「新局」，一路狂扫）。
    if let Some(seed) = scene_seed {
        if seed != 0 && i64::from(seed) != auto_seed {
            return AutoAction::Start;
        }
    }
    // ② 对局结束：采集端已经判定（FIN 之后长时间无包 / 120 s 无流量）
    if ended_at == 0 {
        return AutoAction::None;
    }
    if auto_seed == 0 {
        return AutoAction::None; // 这一局没自动开过，没什么可停
    }
    if auto_ended_at == 0 {
        return AutoAction::NoteEnded;
    }
    if now < auto_ended_at || now - auto_ended_at < AUTO_STOP_GRACE_SECS {
        return AutoAction::None; // 还在宽限期：给结算落盘留时间
    }
    // ③ **停之前复核内存**。
    //
    // 2026-11-28 00:24 实机：采集端看到一条 FIN 就判了对局结束（那时是 16 条 6101 流之一），
    // 15 s 后这里就 `stop()` 了 —— 而游戏正打到 R6 联防作战，**后半场 34 分钟一个数都没记**。
    //
    // 内存这边直接读游戏自己的 `SceneStateData.state`，是「对局还在不在」最硬的证据：
    // 只要它还说是备战 / 作战 / 首领战，采集端那个「结束」就是错的。
    if still_in_match(mem_state) {
        return AutoAction::IgnoreEnded;
    }
    AutoAction::Stop
}

fn auto_once(app: &tauri::AppHandle) {
    let scene = snapshot();
    let capture = running();
    let ended = ended_at();
    let auto_seed = AUTO_SEED.load(Ordering::SeqCst);
    let auto_ended_at = AUTO_ENDED_AT.load(Ordering::SeqCst);
    let mem_state = crate::memrounds::live_state();
    let action = decide(capture, scene.as_ref().map(|s| s.stage_seed), ended, auto_seed, auto_ended_at, now_secs(), mem_state);
    // 诊断：**有结束信号，却决定什么都不做** —— 记一条（限流 5 分钟）。
    // 没有这条，出问题时完全分不清「线程死了」和「决策没触发」（2026-11-28 01:02 卡了半小时）。
    if action == AutoAction::None && ended > 0 {
        let now = now_secs();
        let last = AUTO_IGNORE_LOG.load(Ordering::SeqCst);
        if now < last || now - last > 300 {
            AUTO_IGNORE_LOG.store(now, Ordering::SeqCst);
            crate::log_boot(&format!(
                "自动编排（诊断）：有结束信号但不动 —— capture={capture} scene={:?} auto_seed={auto_seed} auto_ended_at={auto_ended_at} mem_state={mem_state:?}"
                , scene.as_ref().map(|s| s.stage_seed)
            ));
        }
    }
    match action {
        AutoAction::None => {}
        AutoAction::Start => {
            let seed = scene.as_ref().map(|s| s.stage_seed).unwrap_or(0);
            AUTO_SEED.store(i64::from(seed), Ordering::SeqCst);
            AUTO_ENDED_AT.store(0, Ordering::SeqCst);
            // 新一局的对象地址全是新的：强制重扫，别走上一局的缓存快路
            crate::memrounds::start(app.clone(), true);
            crate::log_boot(&format!(
                "自动编排：抓到本局 300（seed={seed}、stage={}）→ 内存扫描已开启",
                scene.as_ref().map(|s| s.stage_id.as_str()).unwrap_or("?")
            ));
        }
        AutoAction::NoteEnded => {
            AUTO_ENDED_AT.store(ended, Ordering::SeqCst);
        }
        AutoAction::IgnoreEnded => {
            // 撤掉这次候选：把计时推到「现在」，15 s 后再复核一次（真结束了那时内存会读到
            // `state = 7/8`，就能正常停了）。日志 5 分钟最多一条，别刷屏。
            AUTO_ENDED_AT.store(now_secs(), Ordering::SeqCst);
            let now = now_secs();
            let last = AUTO_IGNORE_LOG.load(Ordering::SeqCst);
            if now < last || now - last > 300 {
                AUTO_IGNORE_LOG.store(now, Ordering::SeqCst);
                crate::log_boot(&format!(
                    "自动编排：采集端说结束了，但内存还在读到对局中（state={mem_state:?}）→ 忽略这次结束信号、继续扫"
                ));
            }
        }
        AutoAction::Stop => {
            let was_running = crate::memrounds::snapshot_now().running;
            if was_running {
                crate::memrounds::stop();
                crate::log_boot("自动编排：本局已结束 → 内存扫描已停止");
            } else {
                // 已经自己收了工（结算落盘那条路）：静默清记号，但**也要留痕** ——
                // 不然日志里什么都看不到，会以为是「编排线程没跑」。
                crate::log_boot("自动编排：本局已结束（内存扫描已自行收工，无需再停）");
            }
            AUTO_SEED.store(0, Ordering::SeqCst);
            AUTO_ENDED_AT.store(0, Ordering::SeqCst);
        }
    }
}

/// 采集端最近一次看到 **6101** 包的时刻（unix 秒；0 = 不知道）。
///
/// 读采集端写的 `stats.json` 里的 `lastGameAt`。带 **2 秒缓存**：`memrounds` 每 500 ms 一拍，
/// 不能每拍都读文件；而心跳 3 秒一次，2 秒的迟滞对判定没有影响。
fn last_game_at() -> u64 {
    // Rust 采集时这个时刻就在本进程里（旧路径才需要读采集端写的 `stats.json`）
    if RUST_MODE.load(Ordering::SeqCst) {
        return LAST_GAME_MS.load(Ordering::Relaxed) / 1000;
    }
    let now = now_secs();
    if let Ok(g) = LAST_GAME_CACHE.lock() {
        if now >= g.0 && now - g.0 < 2 {
            return g.1;
        }
    }
    let v = out_dir()
        .and_then(|d| std::fs::read_to_string(d.join("stats.json")).ok())
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.get("lastGameAt").and_then(|x| x.as_u64()))
        .unwrap_or(0);
    if let Ok(mut g) = LAST_GAME_CACHE.lock() {
        *g = (now, v);
    }
    v
}

/// 入站包被拦了吗（防火墙「按程序放行」那条，ADR-0171 §4.3）。
///
/// 判据：**上行已经攒了一批、下行一个都没有**。上行 ≈ 0 时不下结论（大厅里没有对局流量，
/// 那不是故障）；一旦有下行就自动解除，不用等下一局。
pub fn inbound_blocked() -> bool {
    let s = stats();
    s.up > 50 && s.down == 0
}

/// 对局最近 `secs` 秒内还有包吗（= 6101 连接还活着）。
///
/// 心跳 3 秒一次，所以 `secs >= 10` 就足够稳。**注意它证明的是「连接活着」**，
/// 不是「内存里那份对象属于这一局」—— 但两者结合能区分「读到旧对象」和「游戏真卡住」。
pub fn game_alive_within(secs: u64) -> bool {
    let at = last_game_at();
    if at == 0 {
        return false;
    }
    let now = now_secs();
    now >= at && now - at <= secs
}

/// `(读这份的时刻, lastGameAt)` —— `last_game_at` 的 2 秒缓存。
static LAST_GAME_CACHE: Mutex<(u64, u64)> = Mutex::new((0, 0));

/// 每 10 秒把统计写一份到 `netsniff/stats.json`，并顺手做**对局结束判定**。
///
/// 为什么：HUD 不开的时候前端不会去拉 `net_state`，出问题时只能看到「一条都没落盘」，
/// 分不清是「**根本没收到包**」还是「**收到了但断不出帧**」。落一份在盘上，打完一局直接看
/// JSON 就知道该查哪边（`pkts` 那一格专治这个）。
///
/// 10 s 是跟着旧采集端的节奏（`memrounds` 的漏怪计数在 `leaks.jsonl` 没正文时退回读这里的
/// `ids`，30 s 的滞后会把「哪一回合漏的」记错）。
///
/// **结束判定也在这条线程里**（每 5 s 一拍）：原来它是单独的看守线程，结果它没跑起来时
/// 整条判据静默失效（2026-12-11 实机：打完了 `scene.json` 还留着、`ended.json` 一直没写）。
/// 合成一条之后只要统计还在更新，结束判定就一定在跑。
fn spawn_watchdog(gen: u64) {
    std::thread::spawn(move || {
        let mut tick: u32 = 0;
        loop {
            std::thread::sleep(std::time::Duration::from_secs(5));
            if WATCH_GEN.load(Ordering::SeqCst) != gen || !RUNNING.load(Ordering::SeqCst) {
                return;
            }
            maybe_mark_ended();
            tick += 1;
            if tick % 2 == 0 {
                write_stats_file();
            }
        }
    });
}

/// 判「这一局结束了」的门槛（毫秒）。
///
/// 阈值 120 s：心跳 3 s 一次，正常对局不会误判；重连的空窗也远小于它。
const ENDED_IDLE_MS: u64 = 120_000;

/// 「这一局还活着吗」的空闲时长（毫秒）：**「上次对局包」与「`scene.json` 年龄」取更小的那个**。
///
/// 两条判据：
///   ① `last_game_ms != 0`（本进程在对局端口上见过包）→ 距离上一包的时长；
///   ② `last_game_ms == 0`（进程是在对局中途 / 结束后才起来的）→ 退回用 `scene.json` 的年龄。
///      没有②的话，中途重启后这一局永远不会被判结束，`scene.json` 会一直挂在盘上。
///
/// 为什么还要跟 `scene.json` 的年龄取 min（ADR-0193）：`802`（本局全量同步）走**匹配服**
/// （`6000/6001`），不更新 `LAST_GAME_MS`。只看①的话，「上一局已经结束两分钟以上 + 这一局刚
/// 匹配到人、`802` 刚写好 `scene.json`」会被判成「这局结束了」—— 删掉 `scene.json` 并写
/// `ended.json`，前端当场清场。2026-12-12 19:27:59 实机就是这样：`802` 那份首领 / 禁用盟约
/// 每 2~6 s 被清一次，直到 `300` 到才稳住，看起来就是「匹配到人时看板什么都没出来」。
///
/// 反过来也成立：`scene.json` 刚写过本身就说明这一局还活着 —— `300` 只在开局发一次，它的年龄
/// 可以是整局时长，不能拿来判空闲。
fn idle_for_ended(last_game_ms: u64, now_ms: u64, scene_mtime_ms: u64) -> u64 {
    let scene_age = now_ms.saturating_sub(scene_mtime_ms);
    if last_game_ms == 0 {
        scene_age
    } else {
        now_ms.saturating_sub(last_game_ms).min(scene_age)
    }
}

/// 对局结束判定：**服务端不发结束消息**，只能从「多久没动静」推（判据见 [`idle_for_ended`]）。
///
/// 成立时写 `ended.json` 并删掉 `scene.json` / `bounty.json`：前端看到 `endedAt` 就把
/// 「本局字段」（首领 / 战场 / 3 类 / 禁用盟约 / 悬赏候选）清掉，否则没开局时还挂着上一局的字。
fn maybe_mark_ended() {
    let Some(dir) = out_dir() else { return };
    let scene = dir.join("scene.json");
    let Ok(meta) = std::fs::metadata(&scene) else {
        return; // 没有 `scene.json` = 这一局不在
    };
    let now_ms = now_millis();
    let scene_mtime_ms = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(now_ms);
    let last = LAST_GAME_MS.load(Ordering::Relaxed);
    let idle_ms = idle_for_ended(last, now_ms, scene_mtime_ms);
    if idle_ms < ENDED_IDLE_MS {
        return;
    }
    // 一行日志：万一以后再被误判，能一眼看出当时两条年龄各是多少
    let since = |ms: u64| now_ms.saturating_sub(ms) / 1000;
    crate::log_boot(&format!(
        "[ended] 判定这一局结束：{:.0} s 没动静（上次对局包 {} / scene {} s 前）→ 删 scene.json",
        idle_ms as f64 / 1000.0,
        if last == 0 { "没见过".to_string() } else { format!("{} s 前", since(last)) },
        since(scene_mtime_ms),
    ));
    let at = now_secs();
    let _ = std::fs::write(dir.join("ended.json"), format!("{{\"at\":{at}}}"));
    let _ = std::fs::remove_file(&scene);
    let _ = std::fs::remove_file(dir.join("bounty.json"));
}

fn write_stats_file() {
    let Ok(appdata) = std::env::var("APPDATA") else {
        return;
    };
    let dir = std::path::Path::new(&appdata)
        .join("com.arknights.strongholdhud")
        .join("netsniff");
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    // Rust 采集时计数只在本进程里，不能走 `stats()`（那会去读旧路径的文件，把自己写成 0）
    let snapshot = if RUST_MODE.load(Ordering::SeqCst) {
        live_stats()
    } else {
        stats()
    };
    if let Ok(json) = serde_json::to_string_pretty(&snapshot) {
        let _ = std::fs::write(dir.join("stats.json"), json);
    }
}

/// 现在（unix 毫秒）。
fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// 扫 `u16 BE 长度 + UTF-8` 串：扫到不像的就前进 1 字节重新对齐。
///
/// `802` 里 `u32` / `u16` 混排、宽度没完全钉死，但**字符串的编码是确定的**，而这些串
/// （`mode_*` / `boss_*` / 类型名 / `band_*` / uid）形状固定、不会误撞。
fn scan_u16_strings(body: &[u8], limit: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 2 <= body.len() && out.len() < limit {
        let ln = u16::from_be_bytes([body[i], body[i + 1]]) as usize;
        if (1..=120).contains(&ln) && i + 2 + ln <= body.len() {
            if let Ok(s) = std::str::from_utf8(&body[i + 2..i + 2 + ln]) {
                if !s.is_empty() && !s.chars().any(|c| c.is_control()) {
                    out.push(s.to_string());
                    i += 2 + ln;
                    continue;
                }
            }
        }
        i += 1;
    }
    out
}

/// `boss_7` 这种。
fn is_boss_id(s: &str) -> bool {
    s.strip_prefix("boss_")
        .map(|r| !r.is_empty() && r.chars().all(|c| c.is_ascii_digit()))
        .unwrap_or(false)
}

/// `act3autochess_m10` / `.../level_act3autochess_m03` 这种 → 赛季 id（`act3autochess`）。
///
/// **不写死哪一季**（ADR-0187）：只认 `act<数字>autochess_m<数字>` 这个形状。写死 `act3` 的后果是
/// 换季之后 `802` 里的战场 id 被整条丢掉（`stageId` 空 → 战场号空），而且没人看得出来是漏解。
/// 赛季 id 本身要交给赛季闸（`memrounds::note_scene_act`）去比数据包。
pub fn act_of_stage_id(s: &str) -> Option<String> {
    let tail = s.rsplit('/').next().unwrap_or(s);
    let tail = tail.strip_prefix("level_").unwrap_or(tail);
    let rest = tail.strip_prefix("act")?;
    let season_digits = rest.chars().take_while(|c| c.is_ascii_digit()).count();
    if season_digits == 0 {
        return None;
    }
    let after = rest[season_digits..].strip_prefix("autochess_")?;
    // 后缀必须是 `m<数字>`（`m03` / `m03-1`）：`act3autochess_enemy_data` 不是地图
    let battlefield = after.strip_prefix('m')?;
    let digits = battlefield.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits == 0 {
        return None;
    }
    Some(format!("act{}autochess", &rest[..season_digits]))
}

/// 这条字符串是不是本模式的关卡 id（形状判据见 `act_of_stage_id`）。
fn is_stage_id(s: &str) -> bool {
    act_of_stage_id(s).is_some()
}

/// 6~12 位纯数字（服务端 uid）。
fn is_uid(s: &str) -> bool {
    (6..=12).contains(&s.len()) && s.chars().all(|c| c.is_ascii_digit())
}

/// 一条 `802` → `NetScene`（只填解出来的，解不出就留空 / 0）。
///
/// 能给的：模式 / **战场** / 首领 / 3 类 / 10 条禁用盟约 / 4 人 uid（2026-11-28 15:37 那局
/// 逐项对过同局的 `300`，全部一致）。**给不了** `hiddenBossId` / `stageSeed` —— 802 里没有，
/// 继续等 `300`；种子留 0 也就不会触发自动开扫（ADR-0060 的口径）。
fn scene_from_802(body: &[u8]) -> NetScene {
    let strs = scan_u16_strings(body, 600);
    let mode_id = strs
        .iter()
        .find(|s| s.starts_with("mode_"))
        .cloned()
        .unwrap_or_default();
    let boss_id = strs
        .iter()
        .find(|s| is_boss_id(s))
        .cloned()
        .unwrap_or_default();
    let stage_id = strs
        .iter()
        .find(|s| is_stage_id(s))
        .cloned()
        .unwrap_or_default();
    let mut enemy_types: Vec<String> = Vec::new();
    for s in &strs {
        if ENEMY_TYPE_NAMES.contains(&s.as_str()) && !enemy_types.contains(s) {
            enemy_types.push(s.clone());
        }
    }
    // 3 类是固定的 3 个（ADR-0042）；扫出更多说明扫错了，宁可不给
    if enemy_types.len() != 3 {
        enemy_types.clear();
    }
    let uids: Vec<String> = strs
        .iter()
        .filter(|s| is_uid(s))
        .take(4)
        .cloned()
        .collect();
    // 10 条禁用盟约也在 802 里；只认「正好 10 条」，多一条少一条都说明扫错了
    let mut banned_bonds: Vec<String> = Vec::new();
    for s in &strs {
        if s.ends_with("Ship") && (5..=24).contains(&s.len()) && !banned_bonds.contains(s) {
            banned_bonds.push(s.clone());
        }
    }
    if banned_bonds.len() != 10 {
        banned_bonds.clear();
    }
    let players = uids
        .into_iter()
        .enumerate()
        .map(|(i, uid)| NetPlayer {
            index: (i + 1) as i32,
            uid,
            // 策略在 `810` 里，802 的 `band_*` 顺序不一定和 uid 对齐 —— 先不猜
            band_id: String::new(),
            nick: String::new(),
            banned_units: Vec::new(),
            diy: Vec::new(),
        })
        .collect();
    NetScene {
        mode_id,
        stage_id,
        boss_id,
        hidden_boss_id: String::new(),
        stage_seed: 0,
        self_index: 0,
        banned_bonds,
        enemy_types,
        players,
        state: 0,
        round: 0,
        got_at: now_secs(),
        src: "match-802".into(),
    }
}

/// `802` → 提前写一份 `scene.json`（选策略那屏就能拿到模式 / 战场 / 首领 / 3 类 / 禁用盟约）。
///
/// 一项都没解出来就不写：空壳会顶掉真正那份 `300`，比没有更糟。
fn on_802(body: &[u8]) {
    let scene = scene_from_802(body);
    if scene.mode_id.is_empty() && scene.boss_id.is_empty() && scene.stage_id.is_empty() {
        return;
    }
    // 完整 body 留一份：战场 id 在 512 之后，hex 记录截不到
    if let Some(d) = out_dir() {
        let _ = std::fs::create_dir_all(&d);
        let _ = std::fs::write(d.join("802-last.bin"), body);
    }
    save_scene(&scene);
}

/// 写 `bounty.json`（形状与旧采集端一致，`bounty_snapshot` 直接读）。
fn save_bounty(b: &NetBounty) {
    let Some(dir) = out_dir() else { return };
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    if let Ok(json) = serde_json::to_string_pretty(b) {
        let _ = std::fs::write(dir.join("bounty.json"), json);
    }
}

/// 解不开的帧留一份原始体（`<id>-raw-<ms>.bin`）。
fn save_raw(id: u32, body: &[u8]) {
    let Some(dir) = out_dir() else { return };
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let _ = std::fs::write(dir.join(format!("{id}-raw-{}.bin", now_millis())), body);
}

/// `302` → 候选写 `bounty.json`（换局 / 非候选帧都不写）。
fn on_302(body: &[u8]) {
    let sp = match decode_302_sp(body) {
        Ok(Some(sp)) => sp,
        // `roundEnemies` 非空 = 这一帧不在可解范围，不是错误
        Ok(None) => return,
        Err(e) => {
            save_raw(ID_CHANGE_STATUS, body);
            STATS.lock().unwrap().last_error = format!("302 解码失败：{e}");
            return;
        }
    };
    if sp.slots.is_empty() {
        return;
    }
    // 种子取**当前这一局**的：`bounty_snapshot` 拿它和 `NetScene.stageSeed` 对账，
    // 换局之后旧候选会被自然丢掉。
    let seed = SCENE
        .lock()
        .unwrap()
        .as_ref()
        .map(|s| s.stage_seed)
        .or_else(|| snapshot().map(|s| s.stage_seed))
        .unwrap_or(0);
    let bounty = NetBounty {
        round: sp.round,
        slots: sp.slots,
        picks: sp.picks,
        sp_id: sp.sp_id,
        fin_ts: sp.fin_ts,
        seed,
        got_at: now_secs(),
        src: "net-rs".into(),
    };
    save_bounty(&bounty);
    STATS.lock().unwrap().bounty_syncs += 1;
}

/// `332` → 把「谁选了第几张」并进 `bounty.json`（没有候选就忽略）。
fn on_332(body: &[u8]) {
    let Ok((uid_index, choice, fin_ts)) = decode_332_pick(body) else {
        return;
    };
    let Some(dir) = out_dir() else { return };
    let Ok(text) = std::fs::read_to_string(dir.join("bounty.json")) else {
        return;
    };
    let Ok(mut b) = serde_json::from_str::<NetBounty>(&text) else {
        return;
    };
    if b.slots.is_empty() {
        return;
    }
    match b.picks.iter_mut().find(|p| p.uid_index == uid_index) {
        Some(p) => p.choice = choice,
        None => b.picks.push(NetBountyPick { uid_index, choice }),
    }
    if fin_ts != 0 {
        b.fin_ts = fin_ts;
    }
    save_bounty(&b);
}

/// 匹配服的一条帧 → 追加到 `match-6001-<ts>.jsonl`（**逐帧取证**）。
///
/// 这是排查 `802` / `810` / `816` 那几屏唯一的一手材料，所以从旧采集端搬过来。
/// 每帧只留前 512 字节 hex：4 人昵称 / 策略都在前半段里。
fn log_match_frame(key: StreamKey, id: u32, body: &[u8]) {
    use std::io::Write;
    if MATCH_LINES.load(Ordering::Relaxed) >= 1200 {
        return;
    }
    let Some(dir) = out_dir() else { return };
    let ts = MATCH_FILE_TS.load(Ordering::Relaxed);
    if ts == 0 {
        return;
    }
    let (_, sp, _, _) = key;
    let dir_tag = if MATCH_PORTS.contains(&sp) { "dn" } else { "up" };
    let hex: String = body.iter().take(512).map(|b| format!("{b:02x}")).collect();
    let line = format!(
        "{{\"ms\":{},\"dir\":\"{dir_tag}\",\"id\":{id},\"n\":{},\"hex\":\"{hex}\"}}\n",
        now_millis(),
        body.len()
    );
    let path = dir.join(format!("match-6001-{ts}.jsonl"));
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        if f.write_all(line.as_bytes()).is_ok() {
            MATCH_LINES.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// 漏怪 / 联防击杀事件（`337` 自己作战 / `369` 联防漏怪 / `367` 联防击杀）追加一行到 `leaks.jsonl`。
///
/// 为什么用毫秒：秒级时间戳分不开「同一回合里连发的几只」，毫秒才能把它们和内存那一拍的
/// 回合对上（`leaks_raw()` 按 `ms` 取本局下界）。正文只留前 128 字节的 hex。
fn append_leak(mid: u32, body: &[u8]) {
    use std::io::Write;
    let Some(dir) = out_dir() else { return };
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let hex: String = body.iter().take(128).map(|b| format!("{b:02x}")).collect();
    let line = format!(
        "{{\"ms\":{},\"id\":{mid},\"n\":{},\"hex\":\"{hex}\"}}\n",
        now_millis(),
        body.len()
    );
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("leaks.jsonl"))
    {
        let _ = f.write_all(line.as_bytes());
    }
}

/// 把解出来的 `300` 落一份 JSON，落在 `%APPDATA%\com.arknights.strongholdhud\netsniff\300-<unix>.json`。
///
/// 为什么要落盘：`300` **一局只发一次**（40 分钟才来一条）。以前它只活在内存里，
/// 重启 app 就没了 —— 2026-11-27 实机就丢过一局的数据，只能等下一局重来。
/// 落一份之后，哪怕当时没看 HUD，事后也能对着 JSON 查。
///
/// 失败一律忽略：这是排查辅助，不能因为它写不了盘就影响抓包主链路。
fn save_scene(scene: &NetScene) {
    // 赛季闸（ADR-0187）：每一局第一次看到 stageId 就把赛季 id 记下来，与契约里的数据包赛季比对。
    // 只从**生产路径**喂（`save_scene_in` 是测试用的，别让测试污染这个全局）。
    crate::memrounds::note_scene_act(&scene.stage_id);
    if let Some(dir) = out_dir() {
        save_scene_in(&dir, scene);
    }
}

/// 写盘本体：**目录由调用方给**。
///
/// 测试必须走 `save_scene_in(临时目录)`，不能走 `save_scene` —— 后者读写的是真实的
/// `%APPDATA%\...\netsniff\`，而它会删 `scene.json` / `ended.json`：2026-12-11 跑
/// `cargo test` 就把线上那局的 `scene.json` 抹掉了（那时要是正在打，HUD 当场丢本局信息）。
fn save_scene_in(dir: &std::path::Path, scene: &NetScene) {
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    // 新的一局来了：撤掉「上一局已结束」的标记，否则前端会一直以为这局结束了
    let _ = std::fs::remove_file(dir.join("ended.json"));
    let Ok(json) = serde_json::to_string_pretty(scene) else {
        return;
    };
    let path = dir.join(format!("300-{}.json", scene.got_at));
    let _ = std::fs::write(&path, &json);
    // `scene.json` 是**当前这一局**的那一份（`snapshot()` / `scene_at()` 读它）。
    let _ = std::fs::write(dir.join("scene.json"), &json);
}

/// `300` 解不开时，把原始体也落一份（`300-raw-<ms>.bin`）。
///
/// 为什么：`300` 一局只有一条，**解不开就等于这一局白抓**。留下原始字节，事后能用
/// `scripts/decode_ark_frames.py` 重新试、或者对着它改宽度 —— 不用再等 40 分钟。
fn save_raw_300(body: &[u8]) {
    let Ok(appdata) = std::env::var("APPDATA") else {
        return;
    };
    let dir = std::path::Path::new(&appdata)
        .join("com.arknights.strongholdhud")
        .join("netsniff");
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let _ = std::fs::write(dir.join(format!("300-raw-{ts}.bin")), body);
}

/// 最近一份落盘的 `300` 在哪个文件（诊断用；没有就空串）。
pub fn last_saved() -> String {
    let Ok(appdata) = std::env::var("APPDATA") else {
        return String::new();
    };
    let dir = std::path::Path::new(&appdata)
        .join("com.arknights.strongholdhud")
        .join("netsniff");
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return String::new();
    };
    let mut best: Option<(std::time::SystemTime, String)> = None;
    for e in rd.flatten() {
        let p = e.path();
        if p.extension().and_then(|x| x.to_str()) != Some("json") {
            continue;
        }
        let Ok(meta) = e.metadata() else { continue };
        let Ok(modified) = meta.modified() else {
            continue;
        };
        let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if best.as_ref().map_or(true, |(t, _)| modified > *t) {
            best = Some((modified, name));
        }
    }
    best.map(|(_, n)| dir.join(n).to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// 诊断：把当前状态写成一行给「内存转储」块看。
pub fn dump_line() -> String {
    let s = stats();
    let mut out = format!(
        "网络旁路：{} · 绑 {} · 包 {} · 上/下 {}:{} · 流 {} · 认出 {} · 帧 {} · 300×{} · {}",
        if running() { "抓包中" } else { "停" },
        bound_ip(),
        s.pkts,
        s.up,
        s.down,
        s.streams,
        s.ours,
        s.frames,
        s.syncs,
        if s.last_error.is_empty() { "—" } else { s.last_error.as_str() }
    );
    if !s.last_stream.is_empty() {
        out.push_str(&format!("\n  认到的流：{}", s.last_stream));
    }
    if !s.ids.is_empty() {
        // BTreeMap 迭代本来就是升序，直接拼
        let parts: Vec<String> = s.ids.iter().map(|(id, n)| format!("{id}×{n}")).collect();
        out.push_str(&format!("\n  帧分布：{}", parts.join(" ")));
    }
    match snapshot() {
        None => out.push_str("\n  还没有 300（进局时服务端才发一次）"),
        Some(n) => out.push_str(&format!(
            "\n  {} / {} / {} / {} / seed {}\n  禁用盟约 {} 条 · 特训 {:?} · 玩家 {}",
            n.mode_id,
            n.stage_id,
            n.boss_id,
            n.hidden_boss_id,
            n.stage_seed,
            n.banned_bonds.len(),
            n.enemy_types,
            n.players.len()
        )),
    }
    out
}

/// 端口常量给前端对账（前端也写死了一份）。
pub fn game_port() -> u16 {
    GAME_PORT
}

/// 便于单测：从一条完整字节流里切帧。
pub fn frames_of(blob: &[u8]) -> Vec<(u32, Vec<u8>)> {
    let mut st = Stream::default();
    st.next = Some(0);
    st.feed(0, blob);
    let mut out = Vec::new();
    while let Some(f) = st.pop_frame() {
        out.push(f);
    }
    out
}

/// 便于单测：一个 IP 包 → (seq, payload)。
pub fn tcp_of(pkt: &[u8]) -> Option<(u32, Vec<u8>)> {
    parse_tcp(pkt).map(|(_, seq, p)| (seq, p.to_vec()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(id: u32, body: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&(body.len() as u32).to_be_bytes());
        v.extend_from_slice(&id.to_be_bytes());
        v.extend_from_slice(body);
        v
    }

    #[test]
    fn 悬赏候选_按种子对账() {
        let json = r#"{"round":3,
            "slots":[{"unitId":"enemyeffect_15_6","slotId":0,"price":0},
                     {"unitId":"enemyeffect_10_4","slotId":1,"price":0}],
            "picks":[{"uidIndex":2,"choice":-1},{"uidIndex":3,"choice":1}],
            "spId":"enemy_initial_4","finTs":1795787822,"seed":205510256,
            "gotAt":1,"src":"net-py"}"#;
        let b = bounty_from_json(json, 205510256).expect("同一局种子");
        assert_eq!(b.round, 3);
        assert_eq!(b.slots.len(), 2);
        assert_eq!(b.slots[0].unit_id, "enemyeffect_15_6");
        assert_eq!(b.slots[1].slot_id, 1);
        assert_eq!(b.picks[0].choice, -1, "0xFF 要落成 -1");
        assert_eq!(b.picks[1].choice, 1);
        assert_eq!(b.sp_id, "enemy_initial_4");

        // 换局（种子不同）= 上一局的候选，不许再显示
        assert!(bounty_from_json(json, 123).is_none());
        // 种子未知（老文件 / 采集端没写）也不能因为对账把真候选丢掉
        assert!(bounty_from_json(json, 0).is_some());
        // 没有候选 = 还没到悬赏档
        assert!(bounty_from_json(r#"{"slots":[]}"#, 1).is_none());
    }

    #[test]
    fn scene_json_缺_diy_也解得出来() {
        // 采集端写 `scene.json`；老版本没有 `diy` 这一格。
        // 缺了它整份 `NetScene` 解析失败 = 自动编排一个 300 都看不到（2026-12-06 实机）。
        let json = r#"{"modeId":"mode_multi_abyss","stageId":"act3autochess_m09","bossId":"boss_4",
            "hiddenBossId":"boss_8","stageSeed":43598573,"selfIndex":4,"bannedBonds":[],
            "enemyTypes":["ELEMENT"],"players":[{"index":4,"uid":"341838758","bandId":"band_harold",
            "nick":"1e0nhardt","bannedUnits":[]}],"state":1,"round":1,"gotAt":1,"src":"net-py"}"#;
        let s: NetScene = serde_json::from_str(json).expect("缺 diy 也要能解");
        assert_eq!(s.stage_seed, 43598573);
        assert_eq!(s.players[0].band_id, "band_harold");
        assert!(s.players[0].diy.is_empty());
    }

    #[test]
    fn 断帧切得干净() {        let mut blob = Vec::new();
        blob.extend(frame(2, &[1, 2, 3]));
        blob.extend(frame(310, &[9; 16]));
        blob.extend(frame(300, &[7; 100]));
        let fs = frames_of(&blob);
        assert_eq!(fs.len(), 3);
        assert_eq!(fs[0].0, 2);
        assert_eq!(fs[1].0, 310);
        assert_eq!(fs[2].0, 300);
        assert_eq!(fs[2].1.len(), 100);
    }

    /// `leaks.jsonl` 现在还要收联防击杀上行（367），老的两条不能丢。
    #[test]
    fn 联防击杀帧也记进_leaks() {
        assert!(is_leak_frame(337));
        assert!(is_leak_frame(369));
        assert!(is_leak_frame(367));
        assert!(!is_leak_frame(300));
        assert!(!is_leak_frame(302));
    }

    // ---- 自动编排（ADR-0060）：`decide` 是纯函数，这里把每条规矩钉住 ----

    #[test]
    fn 自动编排_没抓包就什么都不做() {
        assert_eq!(
            decide(false, Some(123), 1_000, 0, 0, 2_000, None),
            AutoAction::None
        );
    }

    #[test]
    fn 自动编排_新种子开扫() {
        assert_eq!(
            decide(true, Some(123), 0, 0, 0, 2_000, None),
            AutoAction::Start
        );
        // 换局（种子变了）也开
        assert_eq!(
            decide(true, Some(124), 0, 123, 0, 2_000, None),
            AutoAction::Start
        );
    }

    #[test]
    fn 自动编排_同一局重发300不重扫() {
        // 重连会把同一条 300 重发：种子没变就不该再开（否则每次都重扫 5 GB）
        assert_eq!(
            decide(true, Some(123), 0, 123, 0, 2_000, None),
            AutoAction::None
        );
    }

    #[test]
    fn 自动编排_种子解不出来时不拿0当键() {
        // seed = 0 会让「每拍都算新局」，一路狂扫 —— 宁可这一局不自动开
        assert_eq!(decide(true, Some(0), 0, 0, 0, 2_000, None), AutoAction::None);
        assert_eq!(decide(true, Some(0), 0, 0, 0, 9_999, None), AutoAction::None);
    }

    #[test]
    fn 自动编排_结束先记时刻再等宽限() {
        let ended = 10_000u64;
        // 第一次看到结束 → 记时刻
        assert_eq!(
            decide(true, None, ended, 123, 0, ended, None),
            AutoAction::NoteEnded
        );
        // 宽限期内 → 等（结算落盘要时间）
        assert_eq!(
            decide(true, None, ended, 123, ended, ended + AUTO_STOP_GRACE_SECS - 1, None),
            AutoAction::None
        );
        // 宽限期过 → 停
        assert_eq!(
            decide(true, None, ended, 123, ended, ended + AUTO_STOP_GRACE_SECS, None),
            AutoAction::Stop
        );
    }

    #[test]
    fn 自动编排_没开过的局不必停() {
        // app 起来时 `ended.json` 是上一局留下的：没为它开过扫，就别去 stop 别人的线程
        assert_eq!(
            decide(true, None, 10_000, 0, 0, 99_999, None),
            AutoAction::None
        );
    }

    #[test]
    fn 自动编排_新局优先于上一层残留的结束信号() {
        // `ended.json` 还没被采集端删掉，但新一局已经来了 → 开扫，别被旧信号带偏
        assert_eq!(
            decide(true, Some(200), 10_000, 123, 10_000, 99_999, None),
            AutoAction::Start
        );
    }

    // ---- 结束信号的复核（2026-11-28 00:24 那次「R6 停了 34 分钟」的直接防线）----

    #[test]
    fn 自动编排_内存还在对局中就不停() {
        // 采集端看到一条 FIN 就判了结束（那一局 16 条 6101 流，随便一条 FIN 都会误报）——
        // 只要内存还读到「备战 / 作战 / 首领战」，这个结束信号就是错的。
        let ended = 10_000u64;
        for st in [2, 3, 4, 5, 6, 100, 101, 102, 103] {
            assert_eq!(
                decide(true, None, ended, 123, ended, ended + AUTO_STOP_GRACE_SECS, Some(st)),
                AutoAction::IgnoreEnded,
                "state={st} 说明对局还在，不该停"
            );
        }
    }

    #[test]
    fn 自动编排_结算和结束才真停() {
        let ended = 10_000u64;
        for st in [7, 8, 9] {
            assert_eq!(
                decide(true, None, ended, 123, ended, ended + AUTO_STOP_GRACE_SECS, Some(st)),
                AutoAction::Stop,
                "state={st} 是真结束"
            );
        }
        // 内存读不到（游戏关了 / 跟丢了）：没法证明还活着 → 按采集端说的停
        assert_eq!(
            decide(true, None, ended, 123, ended, ended + AUTO_STOP_GRACE_SECS, None),
            AutoAction::Stop
        );
    }

    #[test]
    fn 半帧不吐出() {
        let mut blob = frame(306, &[1; 40]);
        blob.truncate(20);
        assert!(frames_of(&blob).is_empty());
    }

    #[test]
    fn 乱序包补齐() {
        let a = frame(2, &[1; 10]); // 18 字节，占 seq 0..18
        let b = frame(2, &[2; 10]); // 18 字节，占 seq 18..36
        let mut st = Stream::default();
        st.next = Some(0);
        st.feed(18, &b); // 先到后面那段
        st.feed(0, &a); // 再到前面
        let mut ids = Vec::new();
        while let Some(f) = st.pop_frame() {
            ids.push(f.0);
        }
        assert_eq!(ids, vec![2, 2]);
    }

    /// 落盘链路（`save_scene` → `last_saved`）：抓到 `300` 就写一份 JSON，
    /// 这样哪怕当时没看 HUD，事后也能核对。写完自己删掉，不污染用户目录。
    #[test]
    fn 落盘能写能读() {
        // **必须写临时目录**：走真实 `%APPDATA%` 会把线上那局的 `scene.json` / `ended.json` 抹掉
        let dir = std::env::temp_dir().join(format!("sph-netsniff-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let scene = NetScene {
            got_at: 1_730_000_000,
            mode_id: "mode_multi_abyss".into(),
            ..Default::default()
        };
        save_scene_in(&dir, &scene);
        let p = dir.join("300-1730000000.json");
        assert!(p.exists(), "300 文件没写出来");
        let text = std::fs::read_to_string(&p).unwrap_or_default();
        assert!(text.contains("mode_multi_abyss"), "JSON 内容不对：{text}");
        assert!(
            dir.join("scene.json").exists(),
            "scene.json 没写出来（它是当前这一局的标记）"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 回放一整条**真对局**的下行流（`.data/capture/stream6101.bin`，80,708 B）。
    ///
    /// 这是最接近实机的一条验证：把 pcap 里那条流按 seq 拼好、原样喂进来，
    /// 只要 `frames_of` 能断出全部帧（332 条，覆盖 100%）并解出 `300`，就说明
    /// 「抓包侧收全了 → 一定能解」。反过来，实机上 `300×0` 就可以确定是**没收全**
    /// （或那局还没发），不是解码的问题。
    #[test]
    fn 回放真对局流能解出_300() {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../.data/capture/stream6101.bin");
        let blob = match std::fs::read(&p) {
            Ok(b) => b,
            Err(_) => return, // 没导出过：跳过
        };
        let frames = frames_of(&blob);
        assert_eq!(
            frames.len(),
            332,
            "帧数不对（pcap 里是 332，覆盖 100%）—— 断帧逻辑退化了"
        );
        let mut scene = None;
        for (id, body) in &frames {
            if *id == 300 {
                scene = Some(decode_300(body).expect("300 解不开"));
            }
        }
        let s = scene.expect("这条流里没断出 300");
        assert_eq!(s.mode_id, "mode_multi_abyss");
        assert_eq!(s.stage_id, "act3autochess_m03");
        assert_eq!(s.boss_id, "boss_7");
        assert_eq!(s.enemy_types, vec!["ELEMENT", "TIMES", "REBORN"]);
        assert_eq!(s.players.len(), 4);
    }

    /// 拿真抓包的 `300` 体（`.data/capture/frame300.bin`，2026-12-11 那一局的
    /// `300-raw-*.bin`）当回归样本。文件不在就跳过（干净检出上不失败）。
    ///
    /// **期望值取自旧采集端对同一条 body 的输出**（同目录 `300-*.json`）。这条样本是
    /// `stageSeed` 走「固定 4 字节 varint」才会对的那一种：按变长读会多吃一个字节、整帧错位。
    #[test]
    fn 真帧_300_解得对() {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../.data/capture/frame300.bin");
        let body = match std::fs::read(&p) {
            Ok(b) => b,
            Err(_) => return, // 没抓过包：跳过
        };
        let s = decode_300(&body).expect("300 解不开");
        assert_eq!(s.stage_id, "act3autochess_m04");
        assert_eq!(s.boss_id, "boss_7");
        assert_eq!(s.stage_seed, 3_967_236);
        assert_eq!(s.self_index, 2);
        assert_eq!(s.banned_bonds.len(), 10);
        assert_eq!(s.enemy_types, vec!["INVISIBLE", "REFLECTION", "FLY"]);
        assert_eq!(s.players.len(), 4);
        // 每人一份禁用干员（10 组，合计 70+ 枚）
        for p in &s.players {
            assert_eq!(p.banned_units.len(), 10, "{} 的禁用组数不对", p.uid);
            let total: usize = p.banned_units.iter().map(|u| u.chess_identifiers.len()).sum();
            assert!(total > 50, "{} 只解出 {total} 枚禁用干员", p.uid);
        }
        // 自选（DIY）棋子 → 真实干员：P2 那一份有 2 条（ADR-0115）
        assert!(
            s.players.iter().any(|p| p.diy.len() == 2),
            "DIY 映射没解出来"
        );
        assert_eq!(s.state, 1);
        assert_eq!(s.round, 1);
    }

    /// 按线上形状拼一帧 `302.specialPreparation`（字段顺序见 `decode_302_sp` 的注释）。
    fn sp302_body(slots: &[(&str, u8)], picks: &[(u8, u8)], round: u8, fin: i64) -> Vec<u8> {
        let mut b = Vec::new();
        b.push(1); // obUidIndex
        b.push(2); // state
        b.push(round);
        b.extend_from_slice(&1795787822i64.to_be_bytes()); // forceEndTs
        b.extend_from_slice(&0u16.to_be_bytes()); // 人数
        b.extend_from_slice(&0u16.to_be_bytes()); // roundEnemies = 0
        b.extend_from_slice(&1u16.to_be_bytes()); // presence
        b.extend_from_slice(&(slots.len() as u16).to_be_bytes());
        for (unit, slot) in slots {
            b.extend_from_slice(&(unit.len() as u16).to_be_bytes());
            b.extend_from_slice(unit.as_bytes());
            b.push(*slot);
            b.push(0); // price（本季三档全 0）
        }
        b.extend_from_slice(&(picks.len() as u16).to_be_bytes());
        for (uid, ch) in picks {
            b.push(*uid);
            b.push(*ch);
        }
        b.extend_from_slice(&6u16.to_be_bytes());
        b.extend_from_slice(b"spId_x");
        b.extend_from_slice(&fin.to_be_bytes());
        b.push(0); // currQueueIndex
        b.push(0); // isCoopSelection
        b
    }

    #[test]
    fn 悬赏候选_302_解得对() {
        let body = sp302_body(
            &[("enemyeffect_15_6", 0), ("bossInitial_2", 1)],
            &[(1, 255)],
            3,
            1795790000,
        );
        let sp = decode_302_sp(&body)
            .expect("不该失败")
            .expect("该解得出来");
        assert_eq!(sp.round, 3);
        assert_eq!(sp.slots.len(), 2);
        assert_eq!(sp.slots[0].unit_id, "enemyeffect_15_6");
        assert_eq!(sp.slots[1].slot_id, 1);
        // 255 → -1（还没选）
        assert_eq!(sp.picks[0].choice, -1);
        assert_eq!(sp.sp_id, "spId_x");
        assert_eq!(sp.fin_ts, 1795790000);
    }

    #[test]
    fn 悬赏候选_302_带出怪就不解() {
        let mut body = sp302_body(&[("x", 0)], &[], 3, 0);
        // roundEnemies 在 `3 + 8 + 2` = 13 字节处（元素宽度未定，非 0 就不敢往下读）
        body[13..15].copy_from_slice(&2u16.to_be_bytes());
        assert!(decode_302_sp(&body)
            .expect("可解范围外不算错")
            .is_none());
    }

    /// `300.stageSeed` 是**固定 4 字节** varint：第 4 字节高位为 1 也必须停在第 4 字节。
    ///
    /// 这条样本就是实机种子 `205510256`（`70 ac 7f e1`）。按变长读会继续吃掉后面的
    /// `04`（= uidIndex），整帧错位 —— 2026-12-11 用真帧对出来的就是这个坑。
    #[test]
    fn stage_seed_是固定四字节() {
        let body = [0x70u8, 0xac, 0x7f, 0xe1, 0x04];
        let mut r = R::new(&body);
        assert_eq!(r.varint4().unwrap(), 205_510_256);
        assert_eq!(r.p, 4, "必须只吃 4 字节，不能把后面的 uidIndex 也吃掉");
    }

    #[test]
    fn 悬赏候选_332_解得对() {        let mut b = Vec::new();
        b.push(2); // uidIndex
        b.push(255); // choice = -1
        b.extend_from_slice(&1795790000i64.to_be_bytes());
        b.push(0); // currQueueIndex
        let (uid, choice, fin) = decode_332_pick(&b).expect("该解得出来");
        assert_eq!((uid, choice, fin), (2, -1, 1795790000));
    }

    #[test]
    fn 使用装备_323_解得对() {
        // 实机样本：`00000078 00000092 00 ffffffff`（13 字节）
        let mut b = Vec::new();
        b.extend_from_slice(&120i32.to_be_bytes()); // charChessInstId 目标干员
        b.extend_from_slice(&146i32.to_be_bytes()); // equipChessInstId 道具
        b.push(0); // isChangeEquip
        b.extend_from_slice(&(-1i32).to_be_bytes()); // unloadInstId
        let ev = decode_use_equip(&b).expect("13 字节该解得出来");
        assert_eq!(
            (ev.char_inst, ev.equip_inst, ev.is_change, ev.unload_inst),
            (120, 146, false, -1)
        );
        // 少一字节不许瞎解
        assert!(decode_use_equip(&b[..12]).is_err());
    }

    /// 按 11-27 实机 `306` 开头那段（到 charChess 计数 7）补 7 条 charChess 当夹具。
    #[test]
    fn 商店306_实机样本前缀与_char_chess_宽度() {
        let mut b: Vec<u8> = vec![
            0x02, 0x00, 0x1b, 0x03, // uid 2 / hp 27 / round 3
            0x01, 0x00, 0x03, 0x01, // level 1 / coin 0 / up 3 / ref 1
            0x00, 0x00, 0x00, // goodsType 0 / free 0 / special 0
            0x00, 0x01, // goods 计数 1
            0x03, 0x01, 0x01, 0x7e, 0x00, // slot 3 / price 1 / chess 382 / 未冻结
            0x02, // refreshSeq 2
            0x00, 0x07, // charChess 计数 7
        ];
        for i in 0..7i32 {
            b.extend_from_slice(&(1000 + i).to_be_bytes()); // instId
            b.extend_from_slice(&0u16.to_be_bytes()); // equipInstIds 空
            b.extend_from_slice(&((200 + i) as i16).to_be_bytes()); // chessIdentifier
            b.extend_from_slice(&3i16.to_be_bytes()); // bondMaxAdd
            b.push(1); // soldPrice
        }
        // 后面的尾巴（equipChess 等）不在本解码器范围：多给的字节必须被忽略
        b.extend_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);
        let st = decode_shop_status(&b).expect("实机前缀该解得出来");
        assert_eq!(
            (
                st.uid_index,
                st.hp,
                st.round,
                st.level,
                st.coin,
                st.upgrade_price,
                st.refresh_price,
                st.goods_type,
                st.free_refresh_cnt,
                st.special_refresh,
                st.seq
            ),
            (2, 27, 3, 1, 0, 3, 1, 0, 0, false, 2)
        );
        assert_eq!(
            st.goods,
            vec![ShopGoodEvent { slot: 3, chess: 382, price: 1, frozen: false }]
        );
        assert_eq!(st.chars.len(), 7);
        assert_eq!(
            (st.chars[0].inst, st.chars[0].chess, st.chars[0].sold_price),
            (1000, 200, 1)
        );
        assert_eq!(st.chars[6].inst, 1006);
    }

    /// 按线上线序拼一份「商店前缀 + charChess」的 306 正文（给解码 / 跟踪器测试用）。
    fn shop_state_body_with(
        uid: u8,
        round: u8,
        seq: u8,
        goods: &[(u8, u8, i16, bool)],
        chars: &[(i32, &[i32], i16, u8)],
    ) -> Vec<u8> {
        let mut b = Vec::new();
        b.push(uid);
        b.extend_from_slice(&20i16.to_be_bytes()); // hp
        b.push(round);
        b.push(3); // level
        b.push(7); // coin
        b.push(9); // upgradePrice
        b.push(1); // refreshPrice
        b.push(0); // isSpecialGoods
        b.push(1); // freeRefreshCnt
        b.push(0); // specialRefresh
        b.extend_from_slice(&(goods.len() as u16).to_be_bytes());
        for (slot, price, chess, frozen) in goods {
            b.push(*slot);
            b.push(*price);
            b.extend_from_slice(&chess.to_be_bytes());
            b.push(*frozen as u8);
        }
        b.push(seq);
        b.extend_from_slice(&(chars.len() as u16).to_be_bytes());
        for (inst, equips, chess, sold) in chars {
            b.extend_from_slice(&inst.to_be_bytes());
            b.extend_from_slice(&(equips.len() as u16).to_be_bytes());
            for e in *equips {
                b.extend_from_slice(&e.to_be_bytes());
            }
            b.extend_from_slice(&chess.to_be_bytes());
            b.extend_from_slice(&0i16.to_be_bytes()); // bondMaxAdd
            b.push(*sold);
        }
        b
    }

    fn shop_state_fixture(
        round: u8,
        seq: u8,
        goods: &[(u8, u8, i16, bool)],
        chars: &[(i32, i16, u8)],
    ) -> ShopState {
        let c: Vec<(i32, &[i32], i16, u8)> =
            chars.iter().map(|(inst, chess, sold)| (*inst, &[][..], *chess, *sold)).collect();
        let body = shop_state_body_with(2, round, seq, goods, &c);
        decode_shop_status(&body).expect("夹具该解得出来")
    }

    #[test]
    fn 商店306_装备槽吃对宽度且截断报错() {
        let body = shop_state_body_with(
            2,
            5,
            4,
            &[(0, 2, 116, false), (1, 3, 92, true), (3, 1, 382, true)],
            &[(50, &[61, 62], 116, 1), (51, &[], 92, 2)],
        );
        let st = decode_shop_status(&body).expect("该解得出来");
        assert_eq!(st.round, 5);
        assert_eq!(st.seq, 4);
        assert_eq!(st.goods.len(), 3);
        assert_eq!(st.goods[1], ShopGoodEvent { slot: 1, chess: 92, price: 3, frozen: true });
        assert_eq!(st.chars.len(), 2);
        assert_eq!((st.chars[0].inst, st.chars[0].chess, st.chars[0].sold_price), (50, 116, 1));
        assert_eq!((st.chars[1].inst, st.chars[1].chess, st.chars[1].sold_price), (51, 92, 2));
        assert!(decode_shop_status(&body[..body.len() - 1]).is_err(), "少一个 soldPrice 字节不能瞎解");
    }

    #[test]
    fn 商店354_回包_code_与可选状态() {
        let st_body = shop_state_body_with(2, 5, 4, &[(0, 2, 116, true)], &[(50, &[], 116, 1)]);
        // 线上形状（10-23 实机）：请求序号:i32 + code:u8 + u16 计数 1 + PreparationStatus
        let mut counted = Vec::new();
        counted.extend_from_slice(&77i32.to_be_bytes());
        counted.push(0u8);
        counted.extend_from_slice(&1u16.to_be_bytes());
        counted.extend_from_slice(&st_body);
        let (req_seq, code, st) = decode_shop_response(&counted).expect("354 该解得出来");
        assert_eq!(req_seq, 77, "请求序号必须解出来（配对 317 用）");
        assert_eq!(code, 0);
        assert_eq!(st.expect("该有状态").goods[0].chess, 116);
        // 兜底：code 后直接跟状态（仍以前 4 字节请求序号开头）
        let mut direct = Vec::new();
        direct.extend_from_slice(&78i32.to_be_bytes());
        direct.push(0u8);
        direct.extend_from_slice(&st_body);
        let (req_seq, code, st) = decode_shop_response(&direct).expect("直读兜底该解得出来");
        assert_eq!(req_seq, 78);
        assert_eq!(code, 0);
        assert_eq!(st.expect("该有状态").seq, 4);
        // 失败回包可能只有 code；计数 0 也是「没有状态」，不是错误
        let mut fail = Vec::new();
        fail.extend_from_slice(&79i32.to_be_bytes());
        fail.push(1);
        assert_eq!(decode_shop_response(&fail).unwrap(), (79, 1, None));
        fail.extend_from_slice(&0u16.to_be_bytes());
        assert_eq!(decode_shop_response(&fail).unwrap(), (79, 1, None));
        assert!(decode_shop_response(&[]).is_err());
    }

    #[test]
    fn 商店317_325_上行解得对() {
        // 10-23 实机样本：`00000006 02 00` = 请求 6 / slot 2 / 不是特殊商品
        assert_eq!(decode_shop_buy(&[0, 0, 0, 6, 2, 0]).unwrap(), (6, 2, false));
        // `0000000d 01 01` = 请求 13 / slot 1 / 特殊商品
        assert_eq!(decode_shop_buy(&[0, 0, 0, 13, 1, 1]).unwrap(), (13, 1, true));
        assert!(decode_shop_buy(&[0, 0, 0, 6, 2]).is_err(), "少 isSpecial 字节不行");
        let mut d = Vec::new();
        d.extend_from_slice(&900i32.to_be_bytes());
        d.push(0);
        assert_eq!(decode_shop_destroy(&d).unwrap(), (900, 0));
        assert!(decode_shop_destroy(&d[..4]).is_err());
    }

    #[test]
    fn 商店302_扫描能从整帧里找回本机状态() {
        let mut st_body = shop_state_body_with(
            2,
            5,
            4,
            &[(0, 2, 116, false), (1, 3, 92, true)],
            &[(50, &[61, 62], 116, 1)],
        );
        // 302 的 PreparationStatus 在 charChess 之后还有 equip / trap / positions / bonds 四段
        // 列表；扫描用它们把「刚好长得像 store」的假候选挡掉。这里各给 1 条（positions 4×i32）。
        st_body.extend_from_slice(&1u16.to_be_bytes());
        st_body.extend_from_slice(&7i32.to_be_bytes());
        st_body.extend_from_slice(&42u16.to_be_bytes());
        st_body.extend_from_slice(&0u16.to_be_bytes()); // trap 空
        st_body.extend_from_slice(&1u16.to_be_bytes());
        for v in [9i32, 3, 0, 1] {
            st_body.extend_from_slice(&v.to_be_bytes());
        }
        st_body.extend_from_slice(&1u16.to_be_bytes());
        st_body.push(1); // bondIdentifier
        st_body.extend_from_slice(&2u16.to_be_bytes()); // persist
        st_body.extend_from_slice(&1u16.to_be_bytes()); // tmp
        st_body.push(2); // charCnt
        st_body.push(1); // isActive

        let mut body = vec![0u8, 3, 5]; // obUidIndex / state / round（扫描只看 round）
        body.extend_from_slice(&[0xAA; 37]);
        let at = body.len();
        body.extend_from_slice(&st_body);
        body.extend_from_slice(&[0xBB; 17]);
        let st = scan_shop_state_in_302(&body, 2).expect("该从 302 整帧里扫出本机状态");
        assert_eq!((st.uid_index, st.round, st.seq), (2, 5, 4));
        assert_eq!(st.goods[1], ShopGoodEvent { slot: 1, chess: 92, price: 3, frozen: true });
        assert_eq!((st.chars[0].inst, st.chars[0].chess), (50, 116));
        assert!(at > 3);
        // 只收本机；header 的 round 与状态对不上也不收
        assert!(scan_shop_state_in_302(&body, 3).is_none());
        let mut bad_round = body.clone();
        bad_round[2] = 6;
        assert!(scan_shop_state_in_302(&bad_round, 2).is_none());
    }

    #[test]
    fn 商店跟踪_刷新只认新的回合序号() {
        let st = shop_state_fixture(
            2,
            5,
            &[(0, 2, 116, false), (1, 3, 92, true)],
            &[(50, 116, 1)],
        );
        let mut t = ShopTracker::default();
        let ev = t.on_status(st.clone(), Some(2));
        assert_eq!(ev.refreshes.len(), 1);
        assert_eq!(ev.refreshes[0].round, 2);
        assert_eq!(ev.refreshes[0].seq, 5);
        assert_eq!(ev.refreshes[0].level, 3);
        assert_eq!(ev.refreshes[0].coin, 7);
        assert_eq!(ev.refreshes[0].upgrade_price, 9);
        assert_eq!(ev.refreshes[0].refresh_price, 1);
        assert_eq!(ev.refreshes[0].free_refresh_cnt, 1);
        assert_eq!(ev.refreshes[0].goods.len(), 2);
        assert_eq!(ev.refreshes[0].goods[1].frozen, true);
        // 同一 (round, seq) 再来：不重复记
        assert!(t.on_status(st.clone(), Some(2)).refreshes.is_empty());
        // 同一刷新买完少了一格：仍不算新刷新，只更新 current
        let mut after = st.clone();
        after.goods.truncate(1);
        assert!(t.on_status(after.clone(), Some(2)).refreshes.is_empty());
        assert_eq!(t.current.as_ref().unwrap().goods.len(), 1);
        // 新 refreshSeq
        let mut n = after.clone();
        n.seq = 6;
        assert_eq!(t.on_status(n, Some(2)).refreshes[0].seq, 6);
        // 换回合（序号相同也算新的一版）
        let mut r = st.clone();
        r.round = 3;
        r.seq = 6;
        assert_eq!(t.on_status(r, Some(2)).refreshes[0].round, 3);
        // 别人的 uid 不收，也不改 current
        let mut other = st.clone();
        other.uid_index = 3;
        other.seq = 99;
        assert!(t.on_status(other, Some(2)).refreshes.is_empty());
        assert_eq!(t.current.as_ref().unwrap().seq, 6);
    }

    #[test]
    fn 商店跟踪_买入按下单前槽位解析且成功才记() {
        let st = shop_state_fixture(
            2,
            5,
            &[(0, 2, 116, false), (1, 3, 92, false)],
            &[(50, 116, 1)],
        );
        let mut t = ShopTracker::default();
        t.on_status(st.clone(), Some(2));
        t.on_buy(11, 1, false);
        let mut after = st.clone();
        after.goods.remove(1);
        let ev = t.on_buy_response(11, 0, Some(after), Some(2));
        assert_eq!(
            ev.buys,
            vec![ShopBuyEvent { round: 2, seq: 5, slot: 1, is_special: false, chess: 92, price: 3 }]
        );
        assert!(ev.refreshes.is_empty(), "同一刷新不因买入再记一条");
        assert!(t.pending_buys.is_empty());
        // 没有 317 的 354（或重复回包）不记购买
        assert!(t.on_buy_response(11, 0, None, Some(2)).buys.is_empty());

        // 失败回包（code = 1）：按 req_seq 配对消耗，不记购买
        let mut tf = ShopTracker::default();
        tf.on_status(st.clone(), Some(2));
        tf.on_buy(12, 0, true);
        let mut after_f = st.clone();
        after_f.goods.remove(0);
        let ev = tf.on_buy_response(12, 1, Some(after_f), Some(2));
        assert!(ev.buys.is_empty());
        assert!(tf.pending_buys.is_empty());

        // 317 时槽位查不到 → 同 seq 前后货物差补（且用补到的槽位）
        let mut tg = ShopTracker::default();
        tg.on_status(st.clone(), Some(2));
        tg.on_buy(13, 7, false);
        let mut after_g = st.clone();
        after_g.goods.remove(0);
        let ev = tg.on_buy_response(13, 0, Some(after_g), Some(2));
        assert_eq!(ev.buys.len(), 1);
        assert_eq!((ev.buys[0].slot, ev.buys[0].chess, ev.buys[0].price), (0, 116, 2));

        // 槽位查不到、回包也没少任何一格：不编棋子 / 价格，不记
        let mut tu = ShopTracker::default();
        tu.on_status(st.clone(), Some(2));
        tu.on_buy(14, 7, false);
        assert!(tu.on_buy_response(14, 0, Some(st.clone()), Some(2)).buys.is_empty());

        // req_seq 对不上：不凭 FIFO 乱配，已挂的 317 仍在等自己的 354
        let mut tw = ShopTracker::default();
        tw.on_status(st.clone(), Some(2));
        tw.on_buy(15, 1, false);
        let mut after_w = st.clone();
        after_w.goods.remove(1);
        assert!(tw.on_buy_response(999, 0, Some(after_w.clone()), Some(2)).buys.is_empty());
        assert_eq!(tw.pending_buys.len(), 1);
        let ev = tw.on_buy_response(15, 0, Some(after_w), Some(2));
        assert_eq!(ev.buys.len(), 1);
        assert_eq!(ev.buys[0].slot, 1);
        assert_eq!(ev.buys[0].chess, 92);
    }

    #[test]
    fn 商店跟踪_回合翻页与刷新等待期间不拿旧店配买入() {
        let st = shop_state_fixture(
            2,
            5,
            &[(0, 2, 116, false), (1, 3, 92, false)],
            &[(50, 116, 1)],
        );
        // 302 头已经翻到 R3，但新回合的商店状态还没来：current 仍是 R2 的店。
        let mut t = ShopTracker::default();
        t.on_status(st.clone(), Some(2));
        t.note_round(3);
        t.on_buy(21, 1, false);
        let mut next = st.clone();
        next.round = 3;
        next.seq = 6;
        next.goods = vec![ShopGoodEvent { slot: 0, chess: 999, price: 1, frozen: false }];
        let ev = t.on_buy_response(21, 0, Some(next), Some(2));
        assert!(ev.buys.is_empty(), "旧回合的槽位不许当成 R3 的购买");
        assert_eq!(ev.refreshes.len(), 1, "回包带来的 R3 新店照常记快照");
        assert_eq!(t.current.as_ref().unwrap().round, 3);

        // 315 刷新请求发出、新状态还没到时：同回合的旧 seq 也不能配。
        let mut t2 = ShopTracker::default();
        t2.on_status(st.clone(), Some(2));
        t2.note_refresh_request();
        t2.on_buy(22, 1, false);
        let mut newseq = st.clone();
        newseq.seq = 6;
        newseq.goods[1] = ShopGoodEvent { slot: 1, chess: 999, price: 3, frozen: false };
        let ev = t2.on_buy_response(22, 0, Some(newseq), Some(2));
        assert!(ev.buys.is_empty());
        assert_eq!(ev.refreshes.len(), 1);
        // 新店状态已到：之后的买入才按新槽位解析。
        t2.on_buy(23, 1, false);
        let mut after = t2.current.clone().unwrap();
        after.goods.remove(1);
        let ev = t2.on_buy_response(23, 0, Some(after), Some(2));
        assert_eq!(ev.buys.len(), 1);
        assert_eq!(ev.buys[0].chess, 999);
    }

    #[test]
    fn 商店跟踪_325_只把干员当卖出() {
        let st = shop_state_fixture(
            4,
            9,
            &[],
            &[(300, 777, 1), (301, 778, 2)],
        );
        let mut t = ShopTracker::default();
        t.on_status(st, Some(2));
        let ev = t.on_destroy(300, 0);
        assert_eq!(
            ev.sells,
            vec![ShopSellEvent { round: 4, seq: 9, inst: 300, chess: 777, price: 1 }]
        );
        assert!(ev.refreshes.is_empty());
        // 装备 / 法术 / 装置是销毁，不是卖出
        assert!(t.on_destroy(301, 1).sells.is_empty());
        assert!(t.on_destroy(301, 2).sells.is_empty());
        assert!(t.on_destroy(301, 3).sells.is_empty());
        // 实例对不上不记
        assert!(t.on_destroy(999, 0).sells.is_empty());
    }

    fn u16_str(b: &mut Vec<u8>, s: &str) {
        b.extend_from_slice(&(s.len() as u16).to_be_bytes());
        b.extend_from_slice(s.as_bytes());
    }

    #[test]
    fn 匹配服_802_扫得出本局信息() {
        let mut body = Vec::new();
        // 混排的数值字段：扫描器必须靠「u16 长度 + UTF-8」自己对齐
        body.extend_from_slice(&0x1122_3344u32.to_be_bytes());
        u16_str(&mut body, "mode_multi_abyss");
        u16_str(&mut body, "boss_7");
        u16_str(&mut body, "ELEMENT");
        u16_str(&mut body, "TIMES");
        u16_str(&mut body, "REBORN");
        for i in 0..10 {
            u16_str(&mut body, &format!("bond{i}Ship"));
        }
        for uid in ["1234567", "2345678", "3456789", "4567890"] {
            u16_str(&mut body, uid);
        }
        u16_str(&mut body, "act3autochess_m10");
        let sc = scene_from_802(&body);
        assert_eq!(sc.mode_id, "mode_multi_abyss");
        assert_eq!(sc.boss_id, "boss_7");
        assert_eq!(sc.stage_id, "act3autochess_m10");
        assert_eq!(sc.enemy_types, vec!["ELEMENT", "TIMES", "REBORN"]);
        assert_eq!(sc.banned_bonds.len(), 10);
        assert_eq!(sc.players.len(), 4);
        assert_eq!(sc.players[0].uid, "1234567");
        // 802 里没有种子：留 0 = 不触发自动开扫（等 `300`）
        assert_eq!(sc.stage_seed, 0);
    }

    /// **要管理员**的集成测试：真起一次采集，看它绑得上、收得到**入站 TCP**。
    ///
    /// 判据就是 ADR-0171 §2 那个 A/B：防火墙没放行时 `tcp_in` 恒为 0，放行了就必然有值。
    /// 默认 `#[ignore]`（会加一条防火墙规则、需要提权、还依赖本机有 TCP 流量），手动跑：
    ///
    /// ```powershell
    /// cargo test --lib 网络采_起得来 -- --ignored --nocapture
    /// ```
    #[test]
    #[ignore = "要管理员 + 会加防火墙规则，手动跑"]
    fn 网络采_起得来() {
        start();
        std::thread::sleep(std::time::Duration::from_secs(5));
        let s = stats();
        stop();
        println!("{s:?}");
        assert!(!s.last_error.contains("要管理员"), "起不来：{}", s.last_error);
        assert!(s.pkts > 0, "5 秒一个包都没收到（绑错网卡 / 没提权）");
        assert!(
            s.tcp_in > 0,
            "一个入站 TCP 都没收到：防火墙规则没生效（pkts={} tcp_out={}）",
            s.pkts,
            s.tcp_out
        );
    }

    #[test]
    fn 关卡_id_与_uid_认得出() {
        assert!(is_stage_id("act3autochess_m03"));
        assert!(is_stage_id(
            "Activities/ACT3AUTOCHESS/level_act3autochess_m11"
        ));
        assert!(!is_stage_id("act3autochess_enemy_data"));
        assert!(!is_stage_id("mode_multi_abyss"));
        // 换季之后形状照样认（ADR-0187）：写死 act3 会把新赛季的战场 id 整条丢掉
        assert!(is_stage_id("act4autochess_m03"));
        assert!(is_stage_id("act2autochess_m01-1"));
        assert!(is_uid("1234567"));
        assert!(!is_uid("12345"));
        assert!(!is_uid("1234567890123"));
    }

    #[test]
    fn 赛季_id_从关卡_id_里取出来() {
        assert_eq!(act_of_stage_id("act3autochess_m03").as_deref(), Some("act3autochess"));
        assert_eq!(
            act_of_stage_id("Activities/ACT4AUTOCHESS/level_act4autochess_m11").as_deref(),
            Some("act4autochess")
        );
        assert_eq!(act_of_stage_id("act2autochess_m01-1").as_deref(), Some("act2autochess"));
        assert_eq!(act_of_stage_id("act3autochess_enemy_data"), None);
        assert_eq!(act_of_stage_id("mode_multi_abyss"), None);
        assert_eq!(act_of_stage_id(""), None);
    }

    /// 拿真抓包的 `802` 体（`.data/capture/frame802.bin`，2026-12-11 那一局的
    /// `802-last.bin`）当回归样本。文件不在就跳过（干净检出上不失败）。
    ///
    /// 期望值来自**旧采集端对同一份输入的输出**，同局的 `300` 也是这几个值 —— 两路互相印证。
    #[test]
    fn 真帧_802_解得对() {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../.data/capture/frame802.bin");
        let body = match std::fs::read(&p) {
            Ok(b) => b,
            Err(_) => return,
        };
        let sc = scene_from_802(&body);
        assert_eq!(sc.mode_id, "mode_multi_abyss");
        assert_eq!(sc.stage_id, "act3autochess_m04");
        assert_eq!(sc.boss_id, "boss_7");
        // 8 种候选里的一局：这一局抽到的是这三类
        assert_eq!(sc.enemy_types, vec!["INVISIBLE", "REFLECTION", "FLY"]);
        assert_eq!(sc.banned_bonds.len(), 10);
        assert!(sc.banned_bonds.iter().any(|b| b == "kazimierzShip"));
        assert_eq!(sc.players.len(), 4);
        assert_eq!(sc.players[0].uid, "341838758");
        assert_eq!(sc.stage_seed, 0);
    }

    /// 结束判定：**刚写过 `scene.json` 就不算空闲**（ADR-0193）。
    ///
    /// 这一项守的是 2026-12-12 那次的实机故障：`802` 走匹配服、不更新 `LAST_GAME_MS`，
    /// 于是「上一局的包龄」把这一局刚到的 `802` 判成了结束（`scene.json` 每 2~6 s 被删一次）。
    #[test]
    fn 结束判定_刚写过_scene_就不算空闲() {
        let now = 1_000_000_000_000u64;
        let stale = now - 600_000; // 上一局最后一个包：10 分钟前
        // ① 上一局早结束了、这一局 `802` 刚写好 → 空闲 = `802` 的年龄（0），不判结束
        assert_eq!(idle_for_ended(stale, now, now), 0);
        assert!(idle_for_ended(stale, now, now - 3_000) < ENDED_IDLE_MS);
        // ② 真结束了：两边都老 → 取更小的那个，超过门槛才成立
        let over = idle_for_ended(now - 130_000, now, now - 600_000);
        assert_eq!(over, 130_000);
        assert!(over >= ENDED_IDLE_MS);
        // ③ 进程中途起来（没见过对局包）：只看 `scene.json` 的年龄
        assert_eq!(idle_for_ended(0, now, now - 600_000), 600_000);
        assert_eq!(idle_for_ended(0, now, now - 1_000), 1_000);
        // ④ 对局包比 `scene.json` 还新：按对局包算（`300` 那一下之后一直有心跳）
        assert_eq!(idle_for_ended(now - 2_000, now, now - 600_000), 2_000);
    }
}
