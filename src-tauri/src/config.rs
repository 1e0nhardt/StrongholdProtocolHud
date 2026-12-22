// 应用配置（JSON 格式）。存储位置：app_data_dir/config.json。
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    pub always_on_top: bool,
    // 桌宠窗口位置（物理像素，左上角），由后端在拖动结束时写入；前端保存配置不会覆盖它
    pub pet_pos: Option<PetPos>,
    // 卫戍协议 HUD 窗口位置（物理像素，左上角），由后端在拖动后（防抖 400ms）写入；
    // 前端保存配置不会覆盖它。形状与 `pet_pos` 完全一样（只有 x/y），直接复用 `PetPos`。
    // 2026-12-05（ADR-0091）起 `hud_pos` 是**实况窗**（`hud`，游戏状态 / 盟约 / 悬赏）的位置。
    pub hud_pos: Option<PetPos>,
    // 信息窗（`hud-info`：敌人图鉴 / 棋子图鉴 / 对局记录 / 内存转储）的位置与尺寸。
    // 它是普通可缩放窗口（ADR-0091 §5），尺寸由用户拖边框决定，两条都由后端防抖落盘；
    // 旧配置里残留的 `hudLayout` / `hudPanePos` / `hudWidth` 反序列化时被静默忽略。
    pub hud_info_pos: Option<PetPos>,
    pub hud_info_size: Option<PetSize>,
    // ── 以下是**前端自己拥有形状**的字段，统一用 `Value` 原样往返 ──
    //
    // **前端 `Config`（`src/types.ts`）里每一个键都必须在这里有对应字段**，否则
    // `save_config` 反序列化时会**静默丢掉**它（`serde` 默认忽略未知字段，且没开
    // `deny_unknown_fields`）：前端看着生效，重启一次就没了。
    //
    // 为什么用 `Value` 而不是具体类型：这些是前端拥有的结构，用具体类型一旦形状对不上，
    // `Config::load` 的 `unwrap_or_default()` 会把**整份配置**重置成默认值。
    // 用 `Value` 则永远能原样往返；要丢也只是丢这一个字段。
    //
    // 集成战略：选中的期数（`rogue_1`~`rogue_6`）
    pub is_topic_id: Value,
    // 集成战略：选中的难度档位（N0 起）
    pub is_difficulty: Value,
    // 集成战略「关卡信息」页波次播放的标定覆盖：按棋盘尺寸（键如 `"8x12"`）
    pub is_map_calibration_by_size: Value,
    // 同上，按单张贴图（键 = `public/is-map-preview/` 下的文件名），优先级更高
    pub is_map_calibration_by_image: Value,
    // 卫戍协议 HUD 的本局记录板（形状由前端 `src/hudModel.ts` 的 `HudRun` 拥有）：
    // 当前回合 / 本局 3 类特训敌人 / 禁用盟约 / 每回合出了哪一类。全部是玩家手点的，
    // 没有识别链（ADR-0033 已下线），见 docs/adr/0037。
    pub hud_run: Value,
    // 卫戍协议 HUD：实机战场图的手动标定（键 `<地形id>-<场地号>`，值 = 4 个角点像素坐标）。
    // 每张场地标一次；形状由前端 `src/types.ts` 的 `act3StageCalibrations` 拥有，见 docs/adr/0037 §6c。
    pub act3_stage_calibrations: Value,
    // 卫戍协议 HUD · 棋子图鉴：每个干员的额外加成档位（`{ "<charId>": 0..3 }`）。
    // 形状由前端 `src/types.ts` 的 `chessBonus` 拥有；写入口是补丁命令 `save_chess_bonus`
    // （落盘 + 广播），见 docs/adr/0089。
    pub chess_bonus: Value,
    // 卫戍协议 HUD · 实况窗：卡片宽度（CSS 像素，240~480，`null` = 320）与每张卡片的
    // 显示 / 默认折叠（`{ "<LiveCardId>": { on, folded } }`）。形状由前端 `src/types.ts` 的
    // `liveWidth` / `liveCards` 拥有；写入口是补丁命令 `save_live_layout`
    // （落盘 + 广播 `live-layout` + 按新宽度重摆窗口），见 docs/adr/0143。
    pub live_width: Value,
    pub live_cards: Value,
    // 卫戍协议 HUD · 全局热键（`{ "toggle": { text, vk, ctrl, alt, shift, win }, "shot": {...} }`）。
    // 形状由前端 `src/types.ts` 的 `hotkeys` 拥有；写入口是 `hud_set_hotkeys`
    // （落盘 + 叫醒热键线程重新登记 + 广播 `hotkey-state`），见 docs/adr/0144。
    pub hotkeys: Value,
    // 卫戍协议 HUD · 实况窗外观（ADR-0236）：四级字号 / 文字透明度 + 卡片底色 / 不透明度 /
    // 显示方式 / 密度。形状由前端 `src/liveAppearance.ts` 拥有；写入口是补丁命令
    // `save_live_appearance`（落盘 + 广播 `live-appearance`）。缺省 Null = 默认观感。
    pub live_appearance: Value,
    // 卫戍协议 HUD · 记录页「我方输出」用哪一档（ADR-0204 §17）：
    // `false`（默认）= 对领袖（上行 `341` 逐击）；`true` = 客户端统计的总输出（含小怪）。
    pub record_output_total: bool,
    // 卫戍协议 HUD · 信息窗退出按钮的默认行为（ADR-0235）：
    // `true`（默认）= 点 ✕ 先弹二次确认卡；`false` = 直接退出进程。
    pub info_exit_confirm: bool,
    // 卫戍协议 HUD · OBS 浏览器源（ADR-0226）：只监听 127.0.0.1 的只读直播源。
    // 默认关闭；端口 17310。写入口是补丁命令 `obs_set`（落盘 + 立即启停）。
    pub obs_enabled: bool,
    pub obs_port: u16,
}

/// OBS 浏览器源的默认端口（ADR-0226）。设置页与 `obs_set` 的校验共用这一份。
pub const OBS_PORT_DEFAULT: u16 = 17310;

/// 端口是否可用：交给用户填的端口从 1024 起（避免和系统保留端口打架），到 65535 为止。
pub fn obs_port_ok(port: u16) -> bool {
    (1024..=65535).contains(&port)
}

/// 桌宠窗口左上角位置（物理像素）。
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PetPos {
    pub x: i32,
    pub y: i32,
}

/// 信息窗的尺寸（**逻辑**像素：换 DPI / 缩放后仍按同一份版式摆）。
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PetSize {
    pub width: f64,
    pub height: f64,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            always_on_top: true,
            pet_pos: None,
            hud_pos: None,
            hud_info_pos: None,
            hud_info_size: None,
            is_topic_id: Value::Null,
            is_difficulty: Value::Null,
            is_map_calibration_by_size: Value::Null,
            is_map_calibration_by_image: Value::Null,
            hud_run: Value::Null,
            act3_stage_calibrations: Value::Null,
            chess_bonus: Value::Null,
            live_width: Value::Null,
            live_cards: Value::Null,
            hotkeys: Value::Null,
            live_appearance: Value::Null,
            record_output_total: false,
            info_exit_confirm: true,
            obs_enabled: false,
            obs_port: OBS_PORT_DEFAULT,
        }
    }
}

impl Config {
    pub fn load(path: &Path) -> Self {
        match std::fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
            Err(_) => Config::default(),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("cannot create config dir: {}", e))?;
        }
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(path, text).map_err(|e| format!("cannot write config: {}", e))
    }
}

#[cfg(test)]
mod tests {
    use super::Config;

    /// 退出确认缺省为真；旧配置 / 空对象不因缺这一格落成「直接退出」（ADR-0235）。
    #[test]
    fn info_exit_confirm_defaults_to_true() {
        assert!(Config::default().info_exit_confirm);
        let old: Config = serde_json::from_str("{}").unwrap();
        assert!(old.info_exit_confirm);
        let off: Config = serde_json::from_str(r#"{"infoExitConfirm":false}"#).unwrap();
        assert!(!off.info_exit_confirm);
    }

    /// 实况窗外观缺省为 Null（前端归一化为默认 = 现状）；写进去的形状原样往返（ADR-0236）。
    #[test]
    fn live_appearance_defaults_to_null_and_roundtrips() {
        assert!(Config::default().live_appearance.is_null());
        let c: Config =
            serde_json::from_str(r#"{"liveAppearance":{"cardStyle":"outline"}}"#).unwrap();
        assert_eq!(
            c.live_appearance.get("cardStyle").and_then(|v| v.as_str()),
            Some("outline")
        );
    }
}
